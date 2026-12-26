//! 动画器：transition 与 keyframes。
//!
//! # 帧内顺序（由调用方保证）
//!
//! 1. 样式重算（仅树 / 状态变化时）→ `styled` 里是**目标值**；
//! 2. [`Animator::sync`]：比对目标值，以"当前动画值"为起点起 transition，记录 keyframes 起始时间；
//! 3. [`Animator::tick`]：把插值结果原地写回 `styled`（不克隆 `ComputedStyle`）；
//! 4. 布局 → 绘制。
//!
//! `sync` 必须在样式重算之后、`tick` 之前调用：它读的是目标值，
//! 而 `tick` 会把动画值写进同一个 `styled`。
//!
//! # 语义
//!
//! - transition 可打断：新目标到来时以"当前动画值"为起点重新起过渡；
//! - keyframes 优先于 transition：同一属性上 animation 覆盖 transition；
//! - 缓动按关键帧区间施加（不是对整体 0→1 施加），与 CSS 一致；
//! - `animation-fill-mode` / `animation-delay` / `infinite` / `alternate` 全部按 CSS 实现；
//! - reduced-motion 由样式引擎产出（时长 `.01ms`、迭代 1 次），动画层照做，
//!   跑完回基础样式而不是停在末帧。

use std::collections::HashMap;

use folio_css::{subst_var, KeyframeSelector, KeyframeTable, Keyframes, Token};
use folio_style::computed::{
    AnimationDirection, AnimationFillMode, AnimationPlayState, ComputedStyle, StyleCtx,
    TransitionProperty,
};
use folio_style::{Environment, NodeId, StyledNode, Tree};
use folio_tokens::{TokenScope, TokenTable, THEME_LIGHT};
use folio_values::Easing;

use crate::prop::{expand_property, interpolate, write_value, AnimProp, AnimValue};

/// 动画槽位：元素本体或它的 `::before` / `::after`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Slot {
    Element,
    Before,
    After,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct SlotKey {
    node: NodeId,
    slot: Slot,
}

struct Transition {
    from: AnimValue,
    to: AnimValue,
    /// 过渡开始时刻（毫秒）。
    start: f64,
    delay: f64,
    duration: f64,
    easing: Easing,
}

struct PropTrack {
    prop: AnimProp,
    /// 上一次 `sync` 看到的目标值（计算样式里的值）。
    target: AnimValue,
    transition: Option<Transition>,
    /// 上一帧是否写过非目标值（用于在动画结束后把基础值写回去）。
    dirty: bool,
}

struct PropStops {
    prop: AnimProp,
    /// `(offset, value)`，按 offset 升序。
    stops: Vec<(f32, AnimValue)>,
}

struct Animation {
    name: String,
    duration: f64,
    delay: f64,
    iterations: f64,
    direction: AnimationDirection,
    fill: AnimationFillMode,
    easing: Easing,
    start: f64,
    /// 暂停时刻（`animation-play-state: paused`）。
    paused_at: Option<f64>,
    stops: Vec<PropStops>,
}

#[derive(Default)]
struct SlotState {
    props: Vec<PropTrack>,
    animations: Vec<Animation>,
    scripted: Vec<Scripted>,
    seen: u64,
}

/// 一段手动发起的过渡（FLIP、滚动补偿等）。
#[derive(Debug, Clone)]
pub struct ScriptedTransition {
    pub prop: AnimProp,
    pub from: AnimValue,
    pub to: AnimValue,
    /// 结束后写回的值；`None` 表示停在 `to`。
    pub restore: Option<AnimValue>,
    /// 时长（毫秒）。
    pub duration_ms: f64,
    pub easing: Easing,
}

struct Scripted {
    prop: AnimProp,
    transition: Transition,
    restore: Option<AnimValue>,
}

/// 动画阶段。
enum Phase {
    /// 延迟阶段（`backwards` / `both` 时取首帧）。
    Before,
    /// 活动期内，已按方向折算的进度。
    At(f32),
    /// 活动期结束（`forwards` / `both` 时取末帧）。
    After,
    /// 不应用（无 fill）。
    Skip,
}

struct TransitionSpec {
    props: Vec<AnimProp>,
    duration: f64,
    delay: f64,
    easing: Easing,
}

/// 时间比较容差（毫秒）。
///
/// 样式里的时长是 `f32` 秒，换算成毫秒会带上 `1e-6` 量级的误差；
/// 帧时刻恰好落在边界上时，用它避免"多跑一帧"。
const EPS: f64 = 1e-4;

/// 动画器：持有每个槽位的 transition 轨道与 keyframes 动画。
pub struct Animator<'a> {
    keyframes: &'a KeyframeTable,
    tokens: &'a TokenTable,
    env: Environment,
    slots: HashMap<SlotKey, SlotState>,
    generation: u64,
    active: bool,
    layout_dirty: bool,
}

impl<'a> Animator<'a> {
    /// 用 keyframes 索引与令牌表构建动画器。
    pub fn new(keyframes: &'a KeyframeTable, tokens: &'a TokenTable) -> Self {
        Self {
            keyframes,
            tokens,
            env: Environment::default(),
            slots: HashMap::new(),
            generation: 0,
            active: false,
            layout_dirty: false,
        }
    }

    /// 更新样式环境（视口尺寸、根字号；keyframes 里的 `var()` 与长度解析要用）。
    pub fn set_environment(&mut self, env: Environment) {
        self.env = env;
    }

    /// 上一帧之后是否仍有活动动画（帧调度据此决定要不要继续重绘）。
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// 上一次 [`Self::tick`] 是否写过影响布局的属性（宿主据此决定要不要重排）。
    ///
    /// `grid-template-rows` 的 `0fr ↔ 1fr` 折叠过渡靠它：这类属性每帧都要重新布局，
    /// 只重绘的话分区高度会卡在最后一帧。
    pub fn layout_dirty(&self) -> bool {
        self.layout_dirty
    }

    /// 当前持有状态的槽位数（诊断用）。
    pub fn slot_count(&self) -> usize {
        self.slots.len()
    }

    /// 丢弃全部状态（整棵树重建时用）。
    pub fn reset(&mut self) {
        self.slots.clear();
        self.active = false;
    }

    /// 手动起一段过渡（FLIP、滚动补偿等）。
    ///
    /// 同一槽位同一属性上已有手动过渡时会被覆盖。
    pub fn start_transition(
        &mut self,
        node: NodeId,
        slot: Slot,
        scripted: ScriptedTransition,
        now: f64,
    ) {
        let state = self.slots.entry(SlotKey { node, slot }).or_default();
        state.scripted.retain(|entry| entry.prop != scripted.prop);
        state.scripted.push(Scripted {
            prop: scripted.prop,
            transition: Transition {
                from: scripted.from,
                to: scripted.to,
                start: now,
                delay: 0.0,
                duration: scripted.duration_ms,
                easing: scripted.easing,
            },
            restore: scripted.restore,
        });
    }

    /// 比对目标值并起过渡 / 启动 keyframes。
    ///
    /// 必须在样式重算之后、`tick` 之前调用（此时 `styled` 里是目标值）。
    pub fn sync(&mut self, tree: &Tree, styled: &[StyledNode], now: f64) {
        self.generation += 1;
        let generation = self.generation;
        let keyframes = self.keyframes;
        let tokens = self.tokens;
        let env = self.env;

        for node in 0..tree.len() {
            if !tree.is_element(node) {
                continue;
            }
            let Some(styled_node) = styled.get(node) else {
                continue;
            };
            for slot in [Slot::Element, Slot::Before, Slot::After] {
                let Some(style) = slot_style(styled_node, slot) else {
                    continue;
                };
                let state = self.slots.entry(SlotKey { node, slot }).or_default();
                state.seen = generation;
                sync_slot(state, tree, node, style, keyframes, tokens, &env, now);
            }
        }

        // 节点消失（树收缩）时丢掉它的状态
        self.slots.retain(|_, state| state.seen == generation);
    }

    /// 把当前时刻的动画值写回 `styled`；返回是否还需要下一帧。
    pub fn tick(&mut self, styled: &mut [StyledNode], now: f64) -> bool {
        let mut active = false;
        let mut written: u32 = 0;
        for (key, state) in self.slots.iter_mut() {
            let Some(styled_node) = styled.get_mut(key.node) else {
                continue;
            };
            let Some(style) = slot_style_mut(styled_node, key.slot) else {
                continue;
            };

            let mut driven: u32 = 0;

            // 手动过渡（FLIP 等）优先于样式里的 transition / keyframes
            for index in (0..state.scripted.len()).rev() {
                let entry = &state.scripted[index];
                let local = now - entry.transition.start;
                let done = local + EPS >= entry.transition.duration;
                let value = if done {
                    entry
                        .restore
                        .clone()
                        .unwrap_or_else(|| entry.transition.to.clone())
                } else {
                    let progress = entry
                        .transition
                        .easing
                        .apply((local / entry.transition.duration).max(0.0) as f32);
                    interpolate(&entry.transition.from, &entry.transition.to, progress)
                };
                let prop = entry.prop;
                write_value(prop, style, &value);
                written |= prop.bit();
                if done {
                    state.scripted.remove(index);
                    if let Some(track) = state.props.iter_mut().find(|track| track.prop == prop) {
                        track.dirty = true;
                    }
                } else {
                    driven |= prop.bit();
                    active = true;
                }
            }

            for animation in &state.animations {
                let phase = animation_phase(animation, now, &mut active);
                if matches!(phase, Phase::Skip) {
                    continue;
                }
                for stops in &animation.stops {
                    if driven & stops.prop.bit() != 0 {
                        // 手动过渡优先
                        continue;
                    }
                    let Some(base) = state
                        .props
                        .iter()
                        .find(|track| track.prop == stops.prop)
                        .map(|track| &track.target)
                    else {
                        continue;
                    };
                    let value = sample(&stops.stops, &phase, &animation.easing, base);
                    write_value(stops.prop, style, &value);
                    written |= stops.prop.bit();
                    driven |= stops.prop.bit();
                }
            }

            for track in state.props.iter_mut() {
                if driven & track.prop.bit() != 0 {
                    // keyframes 优先于 transition
                    track.dirty = true;
                    continue;
                }
                match &track.transition {
                    Some(transition) => {
                        let local = now - transition.start - transition.delay;
                        if local <= 0.0 {
                            write_value(track.prop, style, &transition.from);
                            track.dirty = true;
                            active = true;
                        } else if local + EPS >= transition.duration {
                            write_value(track.prop, style, &transition.to);
                            track.transition = None;
                            track.dirty = false;
                        } else {
                            let progress = transition.easing.apply((local / transition.duration) as f32);
                            let value = interpolate(&transition.from, &transition.to, progress);
                            write_value(track.prop, style, &value);
                            track.dirty = true;
                            active = true;
                        }
                        written |= track.prop.bit();
                    }
                    None => {
                        if track.dirty {
                            // 动画结束后回到基础值
                            write_value(track.prop, style, &track.target);
                            written |= track.prop.bit();
                            track.dirty = false;
                        }
                    }
                }
            }
        }
        self.active = active;
        self.layout_dirty = AnimProp::ALL
            .iter()
            .any(|prop| written & prop.bit() != 0 && prop.affects_layout());
        active
    }
}

#[allow(clippy::too_many_arguments)]
fn sync_slot(
    state: &mut SlotState,
    tree: &Tree,
    node: NodeId,
    style: &ComputedStyle,
    keyframes: &KeyframeTable,
    tokens: &TokenTable,
    env: &Environment,
    now: f64,
) {
    let specs = transition_specs(style);
    let animations = build_animations(state, tree, node, style, keyframes, tokens, env, now);

    let mut watched: u32 = 0;
    for spec in &specs {
        if spec.duration > 0.0 {
            for prop in &spec.props {
                watched |= prop.bit();
            }
        }
    }
    for animation in &animations {
        for stops in &animation.stops {
            watched |= stops.prop.bit();
        }
    }

    // 不再关注的属性：丢掉轨道（样式里已经是目标值）
    state.props.retain(|track| watched & track.prop.bit() != 0);

    for prop in AnimProp::ALL {
        if watched & prop.bit() == 0 {
            continue;
        }
        let value = prop.read(style);
        let spec = specs
            .iter()
            .find(|spec| spec.duration > 0.0 && spec.props.contains(&prop));
        match state.props.iter_mut().find(|track| track.prop == prop) {
            Some(track) => {
                if track.target == value {
                    continue;
                }
                let from = current_value(track, now);
                track.target = value.clone();
                track.transition = spec.map(|spec| Transition {
                    from,
                    to: value,
                    start: now,
                    delay: spec.delay,
                    duration: spec.duration,
                    easing: spec.easing,
                });
                track.dirty = track.transition.is_some();
            }
            None => state.props.push(PropTrack {
                prop,
                target: value,
                transition: None,
                dirty: false,
            }),
        }
    }

    state.animations = animations;
}

/// 轨道当前时刻的动画值（transition 被打断时作为新起点）。
fn current_value(track: &PropTrack, now: f64) -> AnimValue {
    let Some(transition) = &track.transition else {
        return track.target.clone();
    };
    let local = now - transition.start - transition.delay;
    if local <= 0.0 {
        transition.from.clone()
    } else if local + EPS >= transition.duration {
        transition.to.clone()
    } else {
        let progress = transition
            .easing
            .apply((local / transition.duration) as f32);
        interpolate(&transition.from, &transition.to, progress)
    }
}

fn transition_specs(style: &ComputedStyle) -> Vec<TransitionSpec> {
    let names: Vec<String> = match &style.transition_property {
        TransitionProperty::None => return Vec::new(),
        TransitionProperty::All => vec!["all".to_string()],
        TransitionProperty::List(names) => names.clone(),
    };
    names
        .iter()
        .enumerate()
        .map(|(index, name)| TransitionSpec {
            props: expand_property(name),
            duration: time_at(&style.transition_duration, index),
            delay: time_at(&style.transition_delay, index),
            easing: list_at(&style.transition_timing_function, index, Easing::EASE),
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn build_animations(
    state: &SlotState,
    tree: &Tree,
    node: NodeId,
    style: &ComputedStyle,
    keyframes: &KeyframeTable,
    tokens: &TokenTable,
    env: &Environment,
    now: f64,
) -> Vec<Animation> {
    let names: Vec<&str> = style
        .animation_name
        .iter()
        .map(String::as_str)
        .filter(|name| *name != "none")
        .collect();
    if names.is_empty() {
        return Vec::new();
    }
    // 名称序列没变：沿用已有动画的起始时间（改时长 / 延迟不重启）
    let same = state.animations.len() == names.len()
        && state
            .animations
            .iter()
            .zip(&names)
            .all(|(animation, name)| animation.name == *name);

    let mut out = Vec::with_capacity(names.len());
    for (index, name) in names.iter().enumerate() {
        let Some(frames) = keyframes.get(name) else {
            continue;
        };
        let previous = state.animations.iter().find(|animation| animation.name == *name);
        let (mut start, mut paused_at) = match (same, previous) {
            (true, Some(animation)) => (animation.start, animation.paused_at),
            _ => (now, None),
        };
        let playing = list_at(&style.animation_play_state, index, AnimationPlayState::Running);
        match playing {
            AnimationPlayState::Paused => paused_at = Some(paused_at.unwrap_or(now)),
            AnimationPlayState::Running => {
                if let Some(paused) = paused_at.take() {
                    // 恢复播放：从暂停处继续
                    start += now - paused;
                }
            }
        }
        out.push(Animation {
            name: (*name).to_string(),
            duration: time_at(&style.animation_duration, index),
            delay: time_at(&style.animation_delay, index),
            iterations: list_at(&style.animation_iteration_count, index, 1.0f32) as f64,
            direction: list_at(&style.animation_direction, index, AnimationDirection::Normal),
            fill: list_at(&style.animation_fill_mode, index, AnimationFillMode::None),
            easing: list_at(&style.animation_timing_function, index, Easing::EASE),
            start,
            paused_at,
            stops: build_stops(tree, node, style, frames, tokens, env),
        });
    }
    out
}

/// 把 keyframes 的声明解析成每个属性的停靠点（`var()` 已按元素作用域替换）。
fn build_stops(
    tree: &Tree,
    node: NodeId,
    style: &ComputedStyle,
    frames: &Keyframes,
    tokens: &TokenTable,
    env: &Environment,
) -> Vec<PropStops> {
    let scope = scope_of(tree, node);
    let ctx = StyleCtx {
        font_size: style.font_size,
        parent_font_size: style.font_size,
        root_font_size: env.root_font_size,
        viewport_width: env.viewport_width,
        viewport_height: env.viewport_height,
    };
    let mut by_prop: Vec<PropStops> = Vec::new();
    for block in &frames.blocks {
        let offset = match block.selector {
            KeyframeSelector::From => 0.0,
            KeyframeSelector::To => 1.0,
            KeyframeSelector::Percent(percent) => (percent / 100.0).clamp(0.0, 1.0),
        };
        for declaration in &block.declarations {
            let Some(prop) = AnimProp::from_name(&declaration.property) else {
                continue;
            };
            let Some(resolved) = resolve_vars(&declaration.value, style, tokens, &scope) else {
                continue;
            };
            let mut scratch = style.clone();
            if !scratch.apply_longhand(prop.name(), &resolved, &ctx) {
                continue;
            }
            let value = prop.read(&scratch);
            match by_prop.iter_mut().find(|entry| entry.prop == prop) {
                Some(entry) => match entry
                    .stops
                    .iter_mut()
                    .find(|(existing, _)| (*existing - offset).abs() < 1e-6)
                {
                    // 同一 offset 后出现的声明覆盖先出现的
                    Some(slot) => slot.1 = value,
                    None => entry.stops.push((offset, value)),
                },
                None => by_prop.push(PropStops {
                    prop,
                    stops: vec![(offset, value)],
                }),
            }
        }
    }
    for entry in &mut by_prop {
        entry
            .stops
            .sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    }
    by_prop
}

fn resolve_vars(
    tokens: &[Token],
    style: &ComputedStyle,
    table: &TokenTable,
    scope: &TokenScope<'_>,
) -> Option<Vec<Token>> {
    let mut lookup = |name: &str| -> Option<Vec<Token>> {
        if let Some(value) = style.custom.get(name) {
            return Some(value.clone());
        }
        table.raw(name, scope).map(|raw| raw.to_vec())
    };
    subst_var(tokens, &mut lookup).ok()
}

/// 元素所在的主题 / 密度作用域（沿祖先向上找 `data-folio-theme` / `data-f-density`）。
fn scope_of<'t>(tree: &'t Tree, node: NodeId) -> TokenScope<'t> {
    let mut theme: Option<&'t str> = None;
    let mut density: Option<&'t str> = None;
    let mut current = Some(node);
    while let Some(id) = current {
        if theme.is_none() {
            theme = tree.attr(id, "data-folio-theme");
        }
        if density.is_none() {
            density = tree.attr(id, "data-f-density");
        }
        current = tree.parent(id);
    }
    TokenScope::new(theme.unwrap_or(THEME_LIGHT), density)
}

fn animation_phase(animation: &Animation, now: f64, active: &mut bool) -> Phase {
    let time = animation.paused_at.unwrap_or(now);
    let local = time - animation.start - animation.delay;
    let active_duration = if animation.iterations.is_infinite() {
        f64::INFINITY
    } else {
        animation.duration * animation.iterations
    };
    let running = local + EPS < active_duration;
    if running && animation.paused_at.is_none() {
        *active = true;
    }
    if local < 0.0 {
        return match animation.fill {
            AnimationFillMode::Backwards | AnimationFillMode::Both => Phase::Before,
            _ => Phase::Skip,
        };
    }
    if !running {
        return match animation.fill {
            AnimationFillMode::Forwards | AnimationFillMode::Both => Phase::After,
            _ => Phase::Skip,
        };
    }
    if animation.duration <= 0.0 {
        return Phase::After;
    }
    let iteration = (local / animation.duration).floor();
    let raw = ((local - iteration * animation.duration) / animation.duration) as f32;
    let progress = match animation.direction {
        AnimationDirection::Normal => raw,
        AnimationDirection::Reverse => 1.0 - raw,
        AnimationDirection::Alternate => {
            if (iteration as u64).is_multiple_of(2) {
                raw
            } else {
                1.0 - raw
            }
        }
        AnimationDirection::AlternateReverse => {
            if (iteration as u64).is_multiple_of(2) {
                1.0 - raw
            } else {
                raw
            }
        }
    };
    Phase::At(progress.clamp(0.0, 1.0))
}

/// 按关键帧区间采样：缓动施加在区间内，缺首 / 末帧时用基础值补齐。
fn sample(
    stops: &[(f32, AnimValue)],
    phase: &Phase,
    easing: &Easing,
    base: &AnimValue,
) -> AnimValue {
    let progress = match phase {
        Phase::Before => 0.0,
        Phase::After => 1.0,
        Phase::At(progress) => *progress,
        Phase::Skip => return base.clone(),
    };
    let Some((first_offset, first_value)) = stops.first() else {
        return base.clone();
    };
    let (last_offset, last_value) = stops
        .last()
        .expect("stops 非空：上面已检查 first");
    if progress <= *first_offset {
        if *first_offset <= 0.0 {
            return first_value.clone();
        }
        return interpolate(base, first_value, easing.apply(progress / first_offset));
    }
    if progress >= *last_offset {
        if *last_offset >= 1.0 {
            return last_value.clone();
        }
        let local = (progress - last_offset) / (1.0 - last_offset);
        return interpolate(last_value, base, easing.apply(local));
    }
    for window in stops.windows(2) {
        let (from_offset, from_value) = &window[0];
        let (to_offset, to_value) = &window[1];
        if progress >= *from_offset && progress <= *to_offset {
            let span = to_offset - from_offset;
            if span.abs() < f32::EPSILON {
                return to_value.clone();
            }
            let local = (progress - from_offset) / span;
            return interpolate(from_value, to_value, easing.apply(local));
        }
    }
    last_value.clone()
}

fn slot_style(node: &StyledNode, slot: Slot) -> Option<&ComputedStyle> {
    match slot {
        Slot::Element => Some(&node.style),
        Slot::Before => node.before.as_deref(),
        Slot::After => node.after.as_deref(),
    }
}

fn slot_style_mut(node: &mut StyledNode, slot: Slot) -> Option<&mut ComputedStyle> {
    match slot {
        Slot::Element => Some(&mut node.style),
        Slot::Before => node.before.as_deref_mut(),
        Slot::After => node.after.as_deref_mut(),
    }
}

/// 逗号列表按 CSS 规则循环取值；空列表取初始值。
fn list_at<T: Copy>(list: &[T], index: usize, initial: T) -> T {
    if list.is_empty() {
        initial
    } else {
        list[index % list.len()]
    }
}

/// 时间列表（样式里是秒）按索引循环取值，换算成毫秒；空列表取 0。
fn time_at(list: &[f32], index: usize) -> f64 {
    f64::from(list_at(list, index, 0.0)) * 1000.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_css::parse_stylesheet;
    use folio_style::computed::TrackSize;
    use folio_style::{StyleEngine, State};
    use folio_values::{
        parse_easing, parse_transform, Color, ColorValue, Length, Transform, TransformFn,
    };

    fn engine(css: &str) -> (folio_tokens::TokenTable, folio_css::Stylesheet) {
        let (sheet, errors) = parse_stylesheet(css);
        assert!(errors.is_empty(), "{errors:?}");
        (folio_tokens::TokenTable::default(), sheet)
    }

    /// 单元素场景：返回（树, 根节点, 样式表）。
    fn scene(css: &str) -> (Tree, NodeId, folio_tokens::TokenTable, folio_css::Stylesheet) {
        let (tokens, sheet) = engine(css);
        let mut tree = Tree::new();
        let root = tree.element("div");
        tree.set_root(root);
        (tree, root, tokens, sheet)
    }

    fn compute(
        tree: &Tree,
        tokens: &folio_tokens::TokenTable,
        sheet: &folio_css::Stylesheet,
        env: &Environment,
    ) -> Vec<StyledNode> {
        let engine = StyleEngine::new(tokens, &[sheet]);
        engine.compute(tree, env)
    }

    #[test]
    fn transition_runs_and_settles() {
        let css = ".a { background-color: #000000; transition: background-color 200ms linear } \
                   .a.on { background-color: #ffffff }";
        let (mut tree, root, tokens, sheet) = scene(css);
        tree.class(root, "a");
        let env = Environment::default();
        let mut styled = compute(&tree, &tokens, &sheet, &env);
        let mut animator = Animator::new(folio_tokens::keyframes(), &tokens);

        animator.sync(&tree, &styled, 0.0);
        // 首次 sync 只是建轨道：没有动画，不需要下一帧
        assert!(!animator.tick(&mut styled, 0.0));
        assert_eq!(
            styled[root].style.background_color,
            ColorValue::Rgba(Color::rgb(0, 0, 0))
        );

        // 目标变化 → 起过渡
        tree.class(root, "on");
        let styled = compute(&tree, &tokens, &sheet, &env);
        animator.sync(&tree, &styled, 0.0);
        let mut styled = styled;
        assert!(animator.tick(&mut styled, 100.0));
        match styled[root].style.background_color {
            ColorValue::Rgba(c) => assert_eq!((c.r, c.g, c.b), (128, 128, 128)),
            other => panic!("意外的颜色：{other:?}"),
        }
        assert!(animator.tick(&mut styled, 199.0));
        // 结束后落回目标值，不再需要下一帧
        assert!(!animator.tick(&mut styled, 200.0));
        assert_eq!(
            styled[root].style.background_color,
            ColorValue::Rgba(Color::rgb(255, 255, 255))
        );
        assert!(!animator.is_active());
    }

    #[test]
    fn transition_is_interruptible_from_current_value() {
        let css = ".a { opacity: 0; transition: opacity 200ms linear } \
                   .a.mid { opacity: 1 } .a.end { opacity: .2 }";
        let (mut tree, root, tokens, sheet) = scene(css);
        tree.class(root, "a");
        let env = Environment::default();
        let mut animator = Animator::new(folio_tokens::keyframes(), &tokens);

        let mut styled = compute(&tree, &tokens, &sheet, &env);
        animator.sync(&tree, &styled, 0.0);
        animator.tick(&mut styled, 0.0);

        // 第一次变化：0 → 1
        tree.class(root, "mid");
        styled = compute(&tree, &tokens, &sheet, &env);
        animator.sync(&tree, &styled, 0.0);
        animator.tick(&mut styled, 100.0);
        assert!((styled[root].style.opacity - 0.5).abs() < 1e-6);

        // 中途打断：目标改成 .2，起点应是当前动画值 0.5（而不是旧目标 1）
        tree.class(root, "end");
        styled = compute(&tree, &tokens, &sheet, &env);
        animator.sync(&tree, &styled, 100.0);
        animator.tick(&mut styled, 100.0);
        assert!(
            (styled[root].style.opacity - 0.5).abs() < 1e-6,
            "打断瞬间应保持当前动画值，实际 {}",
            styled[root].style.opacity
        );
        animator.tick(&mut styled, 150.0);
        // 0.5 → 0.2 走了四分之一：0.5 + (0.2 - 0.5) * 0.25 = 0.425
        assert!(
            (styled[root].style.opacity - 0.425).abs() < 1e-6,
            "实际 {}",
            styled[root].style.opacity
        );
    }

    #[test]
    fn keyframes_sample_per_interval_with_fill_and_delay() {
        // f-card-in：from { opacity: 0; transform: translateY(10px) scale(.985) }
        let css = ".a { animation: f-card-in 340ms cubic-bezier(.22, 1, .36, 1) backwards; \
                   animation-delay: calc(var(--i, 0) * 18ms) }";
        let (mut tree, root, tokens, sheet) = scene(css);
        tree.class(root, "a");
        tree.set_style(root, "--i: 12");
        let env = Environment::default();
        let mut animator = Animator::new(folio_tokens::keyframes(), &tokens);
        let mut styled = compute(&tree, &tokens, &sheet, &env);
        animator.sync(&tree, &styled, 0.0);

        // 延迟 12 * 18ms = 216ms：backwards 填充取首帧
        assert!(animator.tick(&mut styled, 100.0));
        assert_eq!(styled[root].style.opacity, 0.0);
        assert_eq!(styled[root].style.transform.ops.len(), 2);

        // 活动期内：进度过半后接近目标
        animator.tick(&mut styled, 216.0 + 340.0);
        assert!((styled[root].style.opacity - 1.0).abs() < 1e-6);
        assert!(styled[root].style.transform.ops.is_empty());

        // 结束后回到基础样式（backwards 不保留末帧），不再需要下一帧
        assert!(!animator.tick(&mut styled, 1000.0));
        assert_eq!(styled[root].style.opacity, 1.0);
    }

    #[test]
    fn infinite_keyframes_keep_requesting_frames() {
        let css = ".a { animation: f-spin .8s linear infinite }";
        let (mut tree, root, tokens, sheet) = scene(css);
        tree.class(root, "a");
        let env = Environment::default();
        let mut animator = Animator::new(folio_tokens::keyframes(), &tokens);
        let mut styled = compute(&tree, &tokens, &sheet, &env);
        animator.sync(&tree, &styled, 0.0);

        assert!(animator.tick(&mut styled, 0.0));
        // 0.8s 一圈：200ms 时转 90°
        animator.tick(&mut styled, 200.0);
        match &styled[root].style.transform.ops[0] {
            TransformFn::Rotate(deg) => assert!((deg - 90.0).abs() < 1e-3, "{deg}"),
            other => panic!("意外的函数：{other:?}"),
        }
        assert!(animator.tick(&mut styled, 10_000.0));
    }

    #[test]
    fn reduced_motion_finishes_immediately() {
        let css = ".a { opacity: 0; transition: opacity 220ms linear } .a.on { opacity: 1 } \
                   @media (prefers-reduced-motion: reduce) { \
                     *, *::before, *::after { transition-duration: .01ms !important; \
                     animation-duration: .01ms !important; animation-iteration-count: 1 !important } \
                   }";
        let (mut tree, root, tokens, sheet) = scene(css);
        tree.class(root, "a");
        let env = Environment {
            prefers_reduced_motion: true,
            ..Environment::default()
        };
        let mut animator = Animator::new(folio_tokens::keyframes(), &tokens);
        let mut styled = compute(&tree, &tokens, &sheet, &env);
        animator.sync(&tree, &styled, 0.0);
        animator.tick(&mut styled, 0.0);

        tree.class(root, "on");
        styled = compute(&tree, &tokens, &sheet, &env);
        animator.sync(&tree, &styled, 0.0);
        // 样式引擎已经把时长压成 .01ms：下一帧就落回目标值，不再需要重绘
        assert!(!animator.tick(&mut styled, 1.0));
        assert_eq!(styled[root].style.opacity, 1.0);
    }

    #[test]
    fn theme_switching_disables_transitions() {
        let css = ".a { background-color: #000000; transition: background-color 220ms linear } \
                   .a.on { background-color: #ffffff } \
                   .f-theme-switching, .f-theme-switching * { transition: none !important }";
        let (mut tree, root, tokens, sheet) = scene(css);
        tree.class(root, "a");
        tree.class(root, "on");
        tree.class(root, "f-theme-switching");
        let env = Environment::default();
        let mut animator = Animator::new(folio_tokens::keyframes(), &tokens);
        let mut styled = compute(&tree, &tokens, &sheet, &env);
        animator.sync(&tree, &styled, 0.0);
        assert!(!animator.tick(&mut styled, 0.0));
        assert_eq!(
            styled[root].style.background_color,
            ColorValue::Rgba(Color::rgb(255, 255, 255))
        );
    }

    #[test]
    fn pseudo_element_slot_is_animated() {
        let css = ".a::before { content: \"\"; left: -100%; transition: left 200ms linear } \
                   .a.on::before { left: 100% }";
        let (mut tree, root, tokens, sheet) = scene(css);
        tree.class(root, "a");
        let env = Environment::default();
        let mut animator = Animator::new(folio_tokens::keyframes(), &tokens);
        let mut styled = compute(&tree, &tokens, &sheet, &env);
        animator.sync(&tree, &styled, 0.0);
        animator.tick(&mut styled, 0.0);

        tree.class(root, "on");
        styled = compute(&tree, &tokens, &sheet, &env);
        animator.sync(&tree, &styled, 0.0);
        animator.tick(&mut styled, 100.0);
        let before = styled[root].before.as_ref().expect("::before 应存在");
        assert_eq!(before.left, Length::Percent(0.0));
        animator.tick(&mut styled, 200.0);
        let before = styled[root].before.as_ref().expect("::before 应存在");
        assert_eq!(before.left, Length::Percent(100.0));
    }

    #[test]
    fn scripted_transition_runs_and_restores() {
        let css = ".a { transform: none }";
        let (mut tree, root, tokens, sheet) = scene(css);
        tree.class(root, "a");
        let env = Environment::default();
        let mut animator = Animator::new(folio_tokens::keyframes(), &tokens);
        let mut styled = compute(&tree, &tokens, &sheet, &env);
        animator.sync(&tree, &styled, 0.0);

        animator.start_transition(
            root,
            Slot::Element,
            ScriptedTransition {
                prop: AnimProp::Transform,
                from: AnimValue::Transform(parse_transform("translate(12px, -8px)").unwrap()),
                to: AnimValue::Transform(parse_transform("translate(0, 0)").unwrap()),
                restore: Some(AnimValue::Transform(Transform::default())),
                duration_ms: 420.0,
                easing: parse_easing("cubic-bezier(.22, 1, .36, 1)").unwrap(),
            },
            0.0,
        );

        // 起点：完整位移
        assert!(animator.tick(&mut styled, 0.0));
        match &styled[root].style.transform.ops[0] {
            TransformFn::Translate(x, y) => {
                assert_eq!(x, &Length::Px(12.0));
                assert_eq!(y, &Length::Px(-8.0));
            }
            other => panic!("意外的函数：{other:?}"),
        }
        // 结束：写回 restore（`none`），不再需要下一帧
        assert!(!animator.tick(&mut styled, 420.0));
        assert!(styled[root].style.transform.ops.is_empty());
    }

    #[test]
    fn real_folio_spinner_pseudo_element_rotates() {
        let mut tree = Tree::new();
        let button = tree.element("button");
        tree.class(button, "f-btn");
        tree.class(button, "f-btn--primary");
        tree.class(button, "is-loading");
        tree.set_root(button);

        let engine = StyleEngine::folio();
        let env = Environment::default();
        let mut styled = engine.compute(&tree, &env);
        assert!(styled[button].before.is_some(), "::before 应存在");

        let mut animator = Animator::new(folio_tokens::keyframes(), folio_tokens::tokens());
        animator.sync(&tree, &styled, 0.0);
        assert!(animator.tick(&mut styled, 200.0));
        let before = styled[button].before.as_ref().expect("::before 应存在");
        match before.transform.ops.first() {
            // .8s 一圈，200ms 时转 90°
            Some(TransformFn::Rotate(deg)) => assert!((deg - 90.0).abs() < 1e-3, "{deg}"),
            other => panic!("意外的变换：{other:?}"),
        }
    }

    #[test]
    fn real_folio_card_enter_staggers_with_index() {
        let mut tree = Tree::new();
        let card = tree.element("div");
        tree.class(card, "f-card");
        tree.class(card, "f-card--enter");
        tree.set_style(card, "--i: 12");
        tree.set_root(card);

        let engine = StyleEngine::folio();
        let env = Environment::default();
        let mut styled = engine.compute(&tree, &env);
        let mut animator = Animator::new(folio_tokens::keyframes(), folio_tokens::tokens());
        animator.sync(&tree, &styled, 0.0);

        // 延迟 12 × 18ms = 216ms：backwards 填充取首帧（opacity 0）
        assert!(animator.tick(&mut styled, 100.0));
        assert_eq!(styled[card].style.opacity, 0.0);
        assert_eq!(styled[card].style.transform.ops.len(), 2);

        // 活动期过半：已接近目标
        animator.tick(&mut styled, 216.0 + 170.0);
        assert!(
            styled[card].style.opacity > 0.5,
            "实际 {}",
            styled[card].style.opacity
        );

        // 结束后回到基础样式（backwards 不保留末帧）
        assert!(!animator.tick(&mut styled, 1000.0));
        assert_eq!(styled[card].style.opacity, 1.0);
        assert!(styled[card].style.transform.ops.is_empty());
    }

    #[test]
    fn hover_state_changes_start_transitions() {
        let css = ".a { background-color: #000000; transition: background-color 200ms linear } \
                   .a:hover { background-color: #ffffff }";
        let (mut tree, root, tokens, sheet) = scene(css);
        tree.class(root, "a");
        let env = Environment::default();
        let mut animator = Animator::new(folio_tokens::keyframes(), &tokens);
        let mut styled = compute(&tree, &tokens, &sheet, &env);
        animator.sync(&tree, &styled, 0.0);
        animator.tick(&mut styled, 0.0);

        tree.node_mut(root).state = State {
            hover: true,
            ..State::default()
        };
        styled = compute(&tree, &tokens, &sheet, &env);
        animator.sync(&tree, &styled, 0.0);
        assert!(animator.tick(&mut styled, 100.0));
        match styled[root].style.background_color {
            ColorValue::Rgba(c) => assert_eq!((c.r, c.g, c.b), (128, 128, 128)),
            other => panic!("意外的颜色：{other:?}"),
        }
    }

    #[test]
    fn paint_only_transition_never_reports_layout_dirty() {
        let css = ".a { background-color: #000000; transition: background-color 200ms linear } \
                   .a.on { background-color: #ffffff }";
        let (mut tree, root, tokens, sheet) = scene(css);
        tree.class(root, "a");
        let env = Environment::default();
        let mut animator = Animator::new(folio_tokens::keyframes(), &tokens);
        let mut styled = compute(&tree, &tokens, &sheet, &env);
        animator.sync(&tree, &styled, 0.0);
        assert!(!animator.tick(&mut styled, 0.0));
        assert!(!animator.layout_dirty());

        tree.class(root, "on");
        styled = compute(&tree, &tokens, &sheet, &env);
        animator.sync(&tree, &styled, 0.0);
        assert!(animator.tick(&mut styled, 100.0));
        assert!(!animator.layout_dirty(), "颜色过渡只需要重绘");
    }

    #[test]
    fn grid_rows_transition_reports_layout_dirty() {
        let css = ".a { display: grid; grid-template-rows: 1fr; \
                   transition: grid-template-rows 200ms linear } \
                   .a.on { grid-template-rows: 0fr }";
        let (mut tree, root, tokens, sheet) = scene(css);
        tree.class(root, "a");
        let env = Environment::default();
        let mut animator = Animator::new(folio_tokens::keyframes(), &tokens);
        let mut styled = compute(&tree, &tokens, &sheet, &env);
        animator.sync(&tree, &styled, 0.0);
        assert!(!animator.tick(&mut styled, 0.0));
        assert!(!animator.layout_dirty(), "没有动画时不需要重排");

        tree.class(root, "on");
        styled = compute(&tree, &tokens, &sheet, &env);
        animator.sync(&tree, &styled, 0.0);
        assert!(animator.tick(&mut styled, 100.0));
        assert!(animator.layout_dirty(), "轨道尺寸变了必须重排");
        // 中间值是 0.5fr（线性缓动的一半）
        match &styled[root].style.grid_rows[..] {
            [TrackSize::Length(Length::Fr(fraction))] => {
                assert!((fraction - 0.5).abs() < 1e-6, "实际 {fraction}");
            }
            other => panic!("意外的轨道：{other:?}"),
        }
        // 结束帧把目标值写回去，同样要重排一次
        assert!(!animator.tick(&mut styled, 200.0));
        assert!(animator.layout_dirty());
        match &styled[root].style.grid_rows[..] {
            [TrackSize::Length(Length::Fr(fraction))] => {
                assert!(fraction.abs() < 1e-6, "实际 {fraction}");
            }
            other => panic!("意外的轨道：{other:?}"),
        }
        // 之后再 tick 不写任何值
        assert!(!animator.tick(&mut styled, 300.0));
        assert!(!animator.layout_dirty());
    }
}
