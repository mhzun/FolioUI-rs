//! 端到端：HTML → 样式 → 布局 → 无障碍树 → UIA provider。
//!
//! COM 部分只做「建对象 + 直接调接口方法」，不依赖窗口、桌面或 UIA 客户端。
//!
//! 注意：实现侧返回空接口指针（UIA 的「没有元素」）时，windows-rs 的调用包装会把它
//! 翻译成 `Err(Error::empty())`，所以下面的辅助函数都把「空错误」当成 `None`。

use std::sync::{Arc, Mutex};

use folio_input::ScrollState;
use folio_layout::{LayoutEngine, LayoutOptions, LayoutTree};
use folio_style::{Environment, NodeId, StyleEngine, StyledNode, Tree};
use folio_text::TextEngine;
use windows::core::{BSTR, IUnknown, Interface, PCWSTR};
use windows::Win32::System::Ole::{SafeArrayDestroy, SafeArrayGetElement};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    ExpandCollapseState_Collapsed, IExpandCollapseProvider, IInvokeProvider,
    IRangeValueProvider, IRawElementProviderFragment, IRawElementProviderFragmentRoot,
    IRawElementProviderSimple, IToggleProvider, IValueProvider, NavigateDirection,
    NavigateDirection_FirstChild, NavigateDirection_LastChild, NavigateDirection_NextSibling,
    NavigateDirection_Parent, NavigateDirection_PreviousSibling, UIA_AutomationIdPropertyId,
    UIA_ControlTypePropertyId, UIA_InvokePatternId, UIA_NamePropertyId, UIA_PATTERN_ID,
    UIA_PROPERTY_ID, UIA_TogglePatternId,
};

use crate::diff::{diff, A11yChange};
use crate::provider::{
    node_provider, root_provider, source_provider, A11yActions, NoActions, ScrollStep,
};
use crate::role::Role;
use crate::tree::{build, A11yInput, A11yNode, A11yTree, Checked, APPEND_RUNTIME_ID};

const HTML: &str = r#"<div class="f-app" id="app">
  <button class="f-btn" id="save">保存</button>
  <input type="checkbox" id="agree" checked aria-label="同意">
  <input type="text" id="name" value="张三">
  <select id="kind"><option>甲</option><option selected>乙</option></select>
  <div class="f-collapse__head" id="more" aria-expanded="false">更多</div>
  <input type="range" id="vol" min="0" max="100" value="40">
  <div class="f-body" id="body" style="height: 100px; overflow: auto"><div style="height: 400px">长内容</div></div>
  <div aria-hidden="true" id="ghost"><button id="ghost-btn">隐藏按钮</button></div>
</div>"#;

const VIEWPORT: (f32, f32) = (800.0, 600.0);

struct Scene {
    tree: Tree,
    styled: Vec<StyledNode>,
    layout: LayoutTree,
}

fn scene_from(html: &str) -> Scene {
    let tree = folio_html::parse(html);
    let engine = StyleEngine::new(folio_tokens::tokens(), &[folio_tokens::sheet()]);
    let styled = engine.compute(&tree, &Environment::default());
    let mut text = TextEngine::new();
    let mut layout_engine = LayoutEngine::new();
    let layout = layout_engine.layout(
        &tree,
        &styled,
        &LayoutOptions {
            viewport_width: VIEWPORT.0,
            viewport_height: VIEWPORT.1,
            device_scale: 1.0,
        },
        &mut text,
    );
    Scene {
        tree,
        styled,
        layout,
    }
}

impl Scene {
    /// 源树改动后重新算样式与布局。
    fn recompute(&mut self) {
        let engine = StyleEngine::new(folio_tokens::tokens(), &[folio_tokens::sheet()]);
        self.styled = engine.compute(&self.tree, &Environment::default());
        let mut text = TextEngine::new();
        let mut layout_engine = LayoutEngine::new();
        self.layout = layout_engine.layout(
            &self.tree,
            &self.styled,
            &LayoutOptions {
                viewport_width: VIEWPORT.0,
                viewport_height: VIEWPORT.1,
                device_scale: 1.0,
            },
            &mut text,
        );
    }

    fn snapshot(&self, focus: Option<NodeId>, scrolls: &ScrollState) -> A11yTree {
        build(&A11yInput {
            tree: &self.tree,
            styled: &self.styled,
            layout: &self.layout,
            scrolls,
            focus,
            viewport: VIEWPORT,
        })
    }

    fn source(&self, id: &str) -> NodeId {
        let mut found = None;
        self.tree.walk(|node| {
            if found.is_none() && self.tree.node(node).id.as_deref() == Some(id) {
                found = Some(node);
            }
        });
        found.unwrap_or_else(|| panic!("源树里没有 id={id}"))
    }
}

fn node<'a>(snapshot: &'a A11yTree, id: &str) -> &'a A11yNode {
    snapshot
        .nodes
        .iter()
        .find(|node| node.automation_id == id)
        .unwrap_or_else(|| panic!("无障碍树里没有 id={id}"))
}

fn index_of(snapshot: &A11yTree, id: &str) -> usize {
    snapshot
        .nodes
        .iter()
        .position(|node| node.automation_id == id)
        .unwrap_or_else(|| panic!("无障碍树里没有 id={id}"))
}

/// 空接口指针不能被 drop。
fn non_null<T: Interface>(value: T) -> Option<T> {
    if value.as_raw().is_null() {
        std::mem::forget(value);
        None
    } else {
        Some(value)
    }
}

/// windows-rs 把「实现返回空接口指针」翻译成空错误。
fn is_null_result<T: Interface>(result: windows::core::Result<T>) -> Option<T> {
    match result {
        Ok(value) => non_null(value),
        Err(error) if error.code().0 == 0 => None,
        Err(error) => panic!("UIA 调用失败：{error:?}"),
    }
}

fn navigate(
    fragment: &IRawElementProviderFragment,
    direction: NavigateDirection,
) -> Option<IRawElementProviderFragment> {
    // SAFETY: provider 是本 crate 建的服务端 provider。
    is_null_result(unsafe { fragment.Navigate(direction) })
}

fn pattern(simple: &IRawElementProviderSimple, id: UIA_PATTERN_ID) -> Option<IUnknown> {
    // SAFETY: provider 是本 crate 建的服务端 provider。
    is_null_result(unsafe { simple.GetPatternProvider(id) })
}

fn property(simple: &IRawElementProviderSimple, id: UIA_PROPERTY_ID) -> VARIANT {
    // SAFETY: provider 是本 crate 建的服务端 provider。
    unsafe { simple.GetPropertyValue(id) }.expect("GetPropertyValue")
}

fn text_property(simple: &IRawElementProviderSimple, id: UIA_PROPERTY_ID) -> String {
    BSTR::try_from(&property(simple, id))
        .expect("BSTR")
        .to_string()
}

fn name_of(simple: &IRawElementProviderSimple) -> String {
    text_property(simple, UIA_NamePropertyId)
}

fn automation_of(simple: &IRawElementProviderSimple) -> String {
    text_property(simple, UIA_AutomationIdPropertyId)
}

#[derive(Default)]
struct Recorder {
    log: Mutex<Vec<String>>,
}

impl Recorder {
    fn push(&self, entry: String) {
        self.log.lock().expect("lock").push(entry);
    }

    fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.log.lock().expect("lock"))
    }
}

impl A11yActions for Recorder {
    fn invoke(&self, node: NodeId) {
        self.push(format!("invoke:{node}"));
    }

    fn set_value(&self, node: NodeId, value: &str) {
        self.push(format!("value:{node}:{value}"));
    }

    fn toggle(&self, node: NodeId) {
        self.push(format!("toggle:{node}"));
    }

    fn set_range_value(&self, node: NodeId, value: f64) {
        self.push(format!("range:{node}:{value}"));
    }

    fn set_expanded(&self, node: NodeId, expanded: bool) {
        self.push(format!("expand:{node}:{expanded}"));
    }

    fn scroll(&self, node: NodeId, horizontal: ScrollStep, vertical: ScrollStep) {
        self.push(format!("scroll:{node}:{horizontal:?}:{vertical:?}"));
    }

    fn set_scroll_percent(&self, node: NodeId, horizontal: f64, vertical: f64) {
        self.push(format!("percent:{node}:{horizontal}:{vertical}"));
    }

    fn select(&self, node: NodeId) {
        self.push(format!("select:{node}"));
    }

    fn set_focus(&self, node: NodeId) {
        self.push(format!("focus:{node}"));
    }
}

#[test]
fn roles_names_and_states_follow_the_dom() {
    let scene = scene_from(HTML);
    let snapshot = scene.snapshot(None, &ScrollState::new());

    let save = node(&snapshot, "save");
    assert_eq!(save.role, Role::Button);
    assert_eq!(save.name, "保存");
    assert!(save.patterns.invoke);
    assert!(save.enabled);
    assert!(!save.offscreen);

    let agree = node(&snapshot, "agree");
    assert_eq!(agree.role, Role::CheckBox);
    assert_eq!(agree.name, "同意");
    assert_eq!(agree.checked, Some(Checked::On));
    assert!(agree.patterns.toggle);

    let name = node(&snapshot, "name");
    assert_eq!(name.role, Role::Edit);
    assert_eq!(name.value.as_deref(), Some("张三"));
    assert!(name.patterns.value);

    let kind = node(&snapshot, "kind");
    assert_eq!(kind.role, Role::ComboBox);
    assert_eq!(kind.value.as_deref(), Some("乙"));

    let more = node(&snapshot, "more");
    assert_eq!(more.role, Role::Button);
    assert_eq!(more.expanded, Some(false));
    assert!(more.patterns.expand_collapse);

    let vol = node(&snapshot, "vol");
    assert_eq!(vol.role, Role::Slider);
    let range = vol.range.expect("范围值");
    assert_eq!((range.value, range.min, range.max), (40.0, 0.0, 100.0));

    let body = node(&snapshot, "body");
    assert!(body.patterns.scroll);
    assert!(body.scroll.is_some_and(|scroll| scroll.max_y > 0.0));

    // `aria-hidden` 对整棵子树生效。
    assert!(snapshot.nodes.iter().all(|node| node.automation_id != "ghost"));
    assert!(snapshot
        .nodes
        .iter()
        .all(|node| node.automation_id != "ghost-btn"));

    // `folio-html` 会把片段包进 html/body。
    assert!(snapshot.root.is_some());
    let app = node(&snapshot, "app");
    assert_eq!(
        app.children
            .first()
            .map(|&index| snapshot.nodes[index].automation_id.as_str()),
        Some("save")
    );
}

#[test]
fn properties_and_patterns_are_exposed() {
    let scene = scene_from(HTML);
    let snapshot = Arc::new(scene.snapshot(None, &ScrollState::new()));
    let index = index_of(&snapshot, "save");
    let provider = node_provider(
        Arc::clone(&snapshot),
        Arc::new(NoActions),
        index,
        0,
        (0.0, 0.0),
    );
    let simple: IRawElementProviderSimple = provider.cast().expect("cast");

    let control = i32::try_from(&property(&simple, UIA_ControlTypePropertyId)).expect("i32");
    assert_eq!(control, 50000);
    assert_eq!(name_of(&simple), "保存");
    assert_eq!(automation_of(&simple), "save");

    assert!(pattern(&simple, UIA_InvokePatternId).is_some());
    assert!(pattern(&simple, UIA_TogglePatternId).is_none(), "按钮不支持 Toggle");
}

#[test]
fn navigation_walks_parents_and_siblings() {
    let scene = scene_from(HTML);
    let snapshot = Arc::new(scene.snapshot(None, &ScrollState::new()));
    let provider_for = |id: &str| {
        source_provider(
            Arc::clone(&snapshot),
            Arc::new(NoActions),
            scene.source(id),
            0,
            (0.0, 0.0),
        )
        .unwrap_or_else(|| panic!("没有 id={id} 的 provider"))
    };

    let save = provider_for("save");
    // 按钮只有文本子节点，无障碍树里没有子节点。
    assert!(navigate(&save, NavigateDirection_FirstChild).is_none());
    // 它是 app 的第一个子节点，没有前一个兄弟。
    assert!(navigate(&save, NavigateDirection_PreviousSibling).is_none());

    let sibling = navigate(&save, NavigateDirection_NextSibling).expect("兄弟");
    let sibling_simple: IRawElementProviderSimple = sibling.cast().expect("cast");
    assert_eq!(name_of(&sibling_simple), "同意");

    let parent = navigate(&save, NavigateDirection_Parent).expect("父节点");
    let parent_simple: IRawElementProviderSimple = parent.cast().expect("cast");
    assert_eq!(automation_of(&parent_simple), "app");

    let app = provider_for("app");
    let last = navigate(&app, NavigateDirection_LastChild).expect("末子节点");
    let last_simple: IRawElementProviderSimple = last.cast().expect("cast");
    assert_eq!(automation_of(&last_simple), "body");

    // 根节点没有父节点。
    let root = root_provider(Arc::clone(&snapshot), Arc::new(NoActions), 0, (0.0, 0.0));
    let root_fragment: IRawElementProviderFragment = root.cast().expect("cast");
    assert!(navigate(&root_fragment, NavigateDirection_Parent).is_none());
}

#[test]
fn actions_reach_the_host() {
    let scene = scene_from(HTML);
    let snapshot = Arc::new(scene.snapshot(None, &ScrollState::new()));
    let recorder = Arc::new(Recorder::default());
    let actions: Arc<dyn A11yActions> = recorder.clone();
    let provider_for = |id: &str| {
        source_provider(
            Arc::clone(&snapshot),
            Arc::clone(&actions),
            scene.source(id),
            0,
            (0.0, 0.0),
        )
        .unwrap_or_else(|| panic!("没有 id={id} 的 provider"))
    };

    let invoke: IInvokeProvider = provider_for("save").cast().expect("cast");
    // SAFETY: provider 是本 crate 建的服务端 provider。
    unsafe { invoke.Invoke() }.expect("invoke");

    let value: IValueProvider = provider_for("name").cast().expect("cast");
    // SAFETY: 同上。
    assert_eq!(unsafe { value.Value() }.expect("value").to_string(), "张三");
    let wide: Vec<u16> = "李四".encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: wide 以 NUL 结尾且在调用期间存活。
    unsafe { value.SetValue(PCWSTR(wide.as_ptr())) }.expect("set value");

    let toggle: IToggleProvider = provider_for("agree").cast().expect("cast");
    // SAFETY: 同上。
    unsafe { toggle.Toggle() }.expect("toggle");

    let range: IRangeValueProvider = provider_for("vol").cast().expect("cast");
    // SAFETY: 同上。
    assert_eq!(unsafe { range.Value() }.expect("value"), 40.0);
    // SAFETY: 同上。
    unsafe { range.SetValue(80.0) }.expect("set range");

    let expand: IExpandCollapseProvider = provider_for("more").cast().expect("cast");
    // SAFETY: 同上。
    assert_eq!(
        unsafe { expand.ExpandCollapseState() }.expect("state"),
        ExpandCollapseState_Collapsed
    );
    // SAFETY: 同上。
    unsafe { expand.Expand() }.expect("expand");

    let log = recorder.take();
    assert!(log.contains(&format!("invoke:{}", scene.source("save"))), "{log:?}");
    assert!(
        log.contains(&format!("value:{}:李四", scene.source("name"))),
        "{log:?}"
    );
    assert!(log.contains(&format!("toggle:{}", scene.source("agree"))), "{log:?}");
    assert!(
        log.contains(&format!("range:{}:80", scene.source("vol"))),
        "{log:?}"
    );
    assert!(
        log.contains(&format!("expand:{}:true", scene.source("more"))),
        "{log:?}"
    );
}

#[test]
fn root_resolves_points_and_focus() {
    let scene = scene_from(HTML);
    let snapshot = Arc::new(scene.snapshot(Some(scene.source("name")), &ScrollState::new()));
    let root = root_provider(Arc::clone(&snapshot), Arc::new(NoActions), 0, (100.0, 50.0));
    let fragment_root: IRawElementProviderFragmentRoot = root.cast().expect("cast");

    // SAFETY: provider 是本 crate 建的服务端 provider。
    let focused = is_null_result(unsafe { fragment_root.GetFocus() }).expect("有焦点节点");
    let focused_simple: IRawElementProviderSimple = focused.cast().expect("cast");
    assert_eq!(automation_of(&focused_simple), "name");

    let save = node(&snapshot, "save");
    let x = f64::from(save.rect[0] + save.rect[2] / 2.0) + 100.0;
    let y = f64::from(save.rect[1] + save.rect[3] / 2.0) + 50.0;
    // SAFETY: 同上。
    let hit = is_null_result(unsafe { fragment_root.ElementProviderFromPoint(x, y) }).expect("命中");
    let hit_simple: IRawElementProviderSimple = hit.cast().expect("cast");
    assert_eq!(automation_of(&hit_simple), "save");

    // 视口外的点没有元素。
    // SAFETY: 同上。
    assert!(is_null_result(unsafe { fragment_root.ElementProviderFromPoint(-500.0, -500.0) }).is_none());
}

#[test]
fn bounding_rectangle_uses_window_origin() {
    let scene = scene_from(HTML);
    let snapshot = Arc::new(scene.snapshot(None, &ScrollState::new()));
    let index = index_of(&snapshot, "save");
    let provider = node_provider(
        Arc::clone(&snapshot),
        Arc::new(NoActions),
        index,
        0,
        (100.0, 50.0),
    );
    // SAFETY: provider 是本 crate 建的服务端 provider。
    let rect = unsafe { provider.BoundingRectangle() }.expect("rect");
    let node = &snapshot.nodes[index];
    assert!((rect.left - (f64::from(node.rect[0]) + 100.0)).abs() < 0.01);
    assert!((rect.top - (f64::from(node.rect[1]) + 50.0)).abs() < 0.01);
    assert!((rect.width - f64::from(node.rect[2])).abs() < 0.01);
    assert!((rect.height - f64::from(node.rect[3])).abs() < 0.01);
}

#[test]
fn runtime_id_is_stable() {
    let scene = scene_from(HTML);
    let snapshot = Arc::new(scene.snapshot(None, &ScrollState::new()));
    let index = index_of(&snapshot, "save");
    let provider = node_provider(
        Arc::clone(&snapshot),
        Arc::new(NoActions),
        index,
        0,
        (0.0, 0.0),
    );
    // SAFETY: provider 是本 crate 建的服务端 provider；数组由我们销毁。
    let array = unsafe { provider.GetRuntimeId() }.expect("runtime id");
    assert!(!array.is_null());
    let mut first = 0i32;
    let mut second = 0i32;
    // SAFETY: 数组是 VT_I4 的一维数组，两个元素都是 i32。
    unsafe {
        let zero = 0i32;
        SafeArrayGetElement(array, &zero, (&mut first as *mut i32).cast()).expect("元素 0");
        let one = 1i32;
        SafeArrayGetElement(array, &one, (&mut second as *mut i32).cast()).expect("元素 1");
        SafeArrayDestroy(array).expect("销毁");
    }
    assert_eq!(first, APPEND_RUNTIME_ID);
    assert_eq!(second, scene.source("save") as i32);
}

#[test]
fn diff_reports_added_and_state_changes() {
    let mut scene = scene_from(HTML);
    let scrolls = ScrollState::new();
    let old = scene.snapshot(None, &scrolls);

    let name_source = scene.source("name");
    let more_source = scene.source("more");
    let app_source = scene.source("app");
    scene.tree.set_attr(name_source, "value", "李四");
    scene.tree.set_attr(more_source, "aria-expanded", "true");
    let extra = scene.tree.element("button");
    scene.tree.set_attr(extra, "id", "extra");
    let extra_text = scene.tree.text("新增");
    scene.tree.append(extra, extra_text);
    scene.tree.append(app_source, extra);
    scene.recompute();

    let new = scene.snapshot(Some(name_source), &scrolls);
    let changes = diff(&old, &new);
    assert!(
        changes
            .iter()
            .any(|change| matches!(change, A11yChange::Added { .. })),
        "{changes:?}"
    );
    assert!(
        changes
            .iter()
            .any(|change| matches!(change, A11yChange::Expanded { .. })),
        "{changes:?}"
    );
    assert!(
        changes
            .iter()
            .any(|change| matches!(change, A11yChange::Value { .. })),
        "{changes:?}"
    );
    assert!(
        changes
            .iter()
            .any(|change| matches!(change, A11yChange::Focus { .. })),
        "{changes:?}"
    );
    assert_eq!(node(&new, "extra").name, "新增");
}
