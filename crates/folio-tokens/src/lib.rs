//! folio-tokens：令牌表与主题 / 密度作用域。
//!
//! 令牌来源是内嵌的原版 `folio.css` 只读快照（`reference/folio.css`），运行时解析一次并缓存。
//! 作用域优先级按源顺序层叠：`:root` < `[data-folio-theme="…"]` < `[data-f-density="…"]`，
//! 同名自定义属性取源顺序最靠后者（与 CSS 层叠一致）。
//!
//! `var()` 替换保持 token 形态：`calc()` / 渐变 / 阴影等具体类型由样式引擎在替换之后解析。

use folio_css::{
    parse_stylesheet, subst_var, AttrOp, KeyframeTable, ParseError, PseudoClass, Selector,
    Stylesheet, Token,
};
use std::collections::HashMap;
use std::sync::OnceLock;

pub mod brand;
pub mod prefs;

pub use brand::{
    apply_brand, auto_ink, brand_css, brand_export, brand_info, brand_inspect, clamp, contrast,
    derive_pair, hsl_to_rgb, luminance, normalize_brand, parse_rgb, rgba, rgb_to_hex, rgb_to_hsl,
    shade, tint, BrandContrast, BrandEntry, BrandExport, BrandInfo, BrandInput, Rgb,
    BRAND_TOKENS,
};
pub use prefs::{Preferences, BRAND_KEY, DENSITY_KEY, THEME_KEY};

/// 内嵌的原版样式表快照（只读，不参与产物构建）。
pub const FOLIO_CSS: &str = include_str!("../../../reference/folio.css");

pub const THEME_LIGHT: &str = "light";
pub const THEME_DARK: &str = "dark";
pub const DENSITY_COMPACT: &str = "compact";

/// 令牌作用域：当前主题名与密度名。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TokenScope<'a> {
    pub theme: &'a str,
    pub density: Option<&'a str>,
}

impl<'a> TokenScope<'a> {
    pub const fn new(theme: &'a str, density: Option<&'a str>) -> Self {
        Self { theme, density }
    }

    pub const LIGHT: TokenScope<'static> = TokenScope::new(THEME_LIGHT, None);
    pub const DARK: TokenScope<'static> = TokenScope::new(THEME_DARK, None);
    pub const LIGHT_COMPACT: TokenScope<'static> =
        TokenScope::new(THEME_LIGHT, Some(DENSITY_COMPACT));
    pub const DARK_COMPACT: TokenScope<'static> =
        TokenScope::new(THEME_DARK, Some(DENSITY_COMPACT));
}

#[derive(Debug, Clone)]
struct Entry {
    order: u32,
    value: Vec<Token>,
}

enum Scope {
    Root,
    Theme(String),
    Density(String),
}

/// 令牌表：三个作用域的自定义属性集合。
#[derive(Debug, Clone, Default)]
pub struct TokenTable {
    base: HashMap<String, Entry>,
    themes: HashMap<String, HashMap<String, Entry>>,
    densities: HashMap<String, HashMap<String, Entry>>,
    base_names: Vec<String>,
}

impl TokenTable {
    /// 从已解析的样式表里抽取 `:root` / `[data-folio-theme]` / `[data-f-density]` 三类规则。
    pub fn from_stylesheet(sheet: &Stylesheet) -> Self {
        let mut table = Self::default();
        for rule in &sheet.rules {
            if !rule.media.is_empty() {
                continue;
            }
            for selector in &rule.selectors {
                let Some(scope) = scope_of(selector) else {
                    continue;
                };
                for decl in &rule.declarations {
                    if !decl.property.starts_with("--") {
                        continue;
                    }
                    let entry = Entry {
                        order: rule.order,
                        value: decl.value.clone(),
                    };
                    match &scope {
                        Scope::Root => {
                            if !table.base.contains_key(&decl.property) {
                                table.base_names.push(decl.property.clone());
                            }
                            table.base.insert(decl.property.clone(), entry);
                        }
                        Scope::Theme(name) => {
                            table
                                .themes
                                .entry(name.clone())
                                .or_default()
                                .insert(decl.property.clone(), entry);
                        }
                        Scope::Density(name) => {
                            table
                                .densities
                                .entry(name.clone())
                                .or_default()
                                .insert(decl.property.clone(), entry);
                        }
                    }
                }
            }
        }
        table
    }

    /// 取未做 `var()` 替换的原始 token 流（源顺序最靠后的作用域优先）。
    pub fn raw(&self, name: &str, scope: &TokenScope<'_>) -> Option<&[Token]> {
        fn consider<'a>(best: &mut Option<&'a Entry>, candidate: Option<&'a Entry>) {
            if let Some(entry) = candidate {
                if best.is_none_or(|b| entry.order > b.order) {
                    *best = Some(entry);
                }
            }
        }

        let mut best: Option<&Entry> = self.base.get(name);
        consider(&mut best, self.themes.get(scope.theme).and_then(|t| t.get(name)));
        if let Some(density) = scope.density {
            consider(&mut best, self.densities.get(density).and_then(|d| d.get(name)));
        }
        best.map(|entry| entry.value.as_slice())
    }

    /// 取完成 `var()` 替换后的 token 流；未定义或替换失败返回 `None`。
    pub fn resolve(&self, name: &str, scope: &TokenScope<'_>) -> Option<Vec<Token>> {
        let raw = self.raw(name, scope)?;
        let mut lookup = |n: &str| self.raw(n, scope).map(|t| t.to_vec());
        subst_var(raw, &mut lookup).ok()
    }

    /// [`TokenTable::resolve`] 的文本形式（诊断与测试用）。
    pub fn resolve_text(&self, name: &str, scope: &TokenScope<'_>) -> Option<String> {
        self.resolve(name, scope).map(|t| folio_css::to_text(&t))
    }

    /// `:root` 中按声明顺序排列的令牌名。
    pub fn names(&self) -> &[String] {
        &self.base_names
    }

    pub fn len(&self) -> usize {
        self.base.len()
    }

    pub fn is_empty(&self) -> bool {
        self.base.is_empty()
    }

    pub fn theme_names(&self) -> Vec<&str> {
        let mut names: Vec<&str> = self.themes.keys().map(|s| s.as_str()).collect();
        names.sort_unstable();
        names
    }

    pub fn density_names(&self) -> Vec<&str> {
        let mut names: Vec<&str> = self.densities.keys().map(|s| s.as_str()).collect();
        names.sort_unstable();
        names
    }
}

fn scope_of(selector: &Selector) -> Option<Scope> {
    if selector.pseudo_element.is_some() || selector.parts.len() != 1 {
        return None;
    }
    let part = &selector.parts[0];
    if part.tag.is_some() || part.id.is_some() || !part.classes.is_empty() {
        return None;
    }
    if part.attributes.len() == 1 && part.pseudos.is_empty() {
        let attr = &part.attributes[0];
        if attr.op != Some(AttrOp::Equal) {
            return None;
        }
        let value = attr.value.clone()?;
        if attr.name.eq_ignore_ascii_case("data-folio-theme") {
            return Some(Scope::Theme(value));
        }
        if attr.name.eq_ignore_ascii_case("data-f-density") {
            return Some(Scope::Density(value));
        }
        return None;
    }
    if part.attributes.is_empty()
        && part.pseudos.len() == 1
        && part.pseudos[0] == PseudoClass::Root
    {
        return Some(Scope::Root);
    }
    None
}

/// 解析内嵌样式表，同时返回解析错误（正常情况下应为空）。
pub fn parse_embedded() -> (Stylesheet, Vec<ParseError>) {
    parse_stylesheet(FOLIO_CSS)
}

/// 内嵌样式表的解析结果（全局缓存，只解析一次）。
pub fn sheet() -> &'static Stylesheet {
    static SHEET: OnceLock<Stylesheet> = OnceLock::new();
    SHEET.get_or_init(|| parse_embedded().0)
}

/// 令牌表（全局缓存）。
pub fn tokens() -> &'static TokenTable {
    static TOKENS: OnceLock<TokenTable> = OnceLock::new();
    TOKENS.get_or_init(|| TokenTable::from_stylesheet(sheet()))
}

/// keyframes 索引（全局缓存）。
pub fn keyframes() -> &'static KeyframeTable {
    static KEYFRAMES: OnceLock<KeyframeTable> = OnceLock::new();
    KEYFRAMES.get_or_init(|| KeyframeTable::from_stylesheet(sheet()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_css::{parse_shadow_list, to_text, MediaQuery};
    use std::collections::BTreeSet;

    #[test]
    fn embedded_stylesheet_parses_clean() {
        let (sheet, errors) = parse_embedded();
        assert!(errors.is_empty(), "{errors:?}");
        assert!(sheet.rules.len() > 300, "规则数异常：{}", sheet.rules.len());
    }

    #[test]
    fn keyframes_cover_all_fifteen() {
        let mut names: Vec<&str> = keyframes().names().collect();
        names.sort_unstable();
        assert_eq!(
            names,
            vec![
                "f-card-in",
                "f-dot-pulse",
                "f-fade",
                "f-glow-shift",
                "f-pop",
                "f-pop-in",
                "f-progress-stripes",
                "f-progress-sweep",
                "f-pulse",
                "f-shake",
                "f-shimmer",
                "f-slide-down",
                "f-spin",
                "f-toast-in",
                "f-toast-out",
            ]
        );
    }

    #[test]
    fn token_scopes_and_overrides() {
        let t = tokens();
        assert!(t.len() > 100, "令牌数异常：{}", t.len());
        assert_eq!(t.theme_names(), vec!["dark"]);
        assert_eq!(t.density_names(), vec!["compact"]);

        assert_eq!(
            t.resolve_text("--f-brand", &TokenScope::LIGHT).as_deref(),
            Some("#e5730f")
        );
        assert_eq!(
            t.resolve_text("--f-bg", &TokenScope::LIGHT).as_deref(),
            Some("#f4f6fa")
        );
        assert_eq!(
            t.resolve_text("--f-bg", &TokenScope::DARK).as_deref(),
            Some("#0c1119")
        );
        assert_eq!(
            t.resolve_text("--f-space-3", &TokenScope::LIGHT).as_deref(),
            Some("12px")
        );
        assert_eq!(
            t.resolve_text("--f-space-3", &TokenScope::LIGHT_COMPACT)
                .as_deref(),
            Some("8px")
        );
        assert!(t.resolve("--f-nope", &TokenScope::LIGHT).is_none());
    }

    #[test]
    fn var_chains_resolve_to_tokens() {
        let t = tokens();
        // --f-radius-card: var(--f-radius-lg)
        assert_eq!(
            t.resolve_text("--f-radius-card", &TokenScope::LIGHT)
                .as_deref(),
            Some("16px")
        );
        // --f-size: calc(13px * var(--f-font-scale))，calc 保持 token 形态
        assert_eq!(
            t.resolve_text("--f-size", &TokenScope::LIGHT).as_deref(),
            Some("calc(13px * 1)")
        );
        // compact 覆盖字号
        assert_eq!(
            t.resolve_text("--f-size", &TokenScope::LIGHT_COMPACT)
                .as_deref(),
            Some("calc(12px * 1)")
        );
        // 三元组令牌 + 渐变里的 var()
        assert_eq!(
            t.resolve_text("--f-brand-grad", &TokenScope::LIGHT)
                .as_deref(),
            Some("linear-gradient(135deg, #ef8a2b 0%, #dc6a12 100%)")
        );
        // 阴影令牌可直接交给值层解析
        let shadow = parse_shadow_list(&t.resolve("--f-shadow-sm", &TokenScope::LIGHT).unwrap())
            .unwrap();
        assert_eq!(shadow.len(), 2);
        assert_eq!(shadow[1].spread, -6.0);
    }

    #[test]
    fn media_queries_are_recognised() {
        let mut kinds: BTreeSet<String> = BTreeSet::new();
        for rule in &sheet().rules {
            for media in &rule.media {
                kinds.insert(match media {
                    MediaQuery::MaxWidth(w) => format!("max-width:{w}"),
                    MediaQuery::PrefersReducedMotionReduce => "reduced-motion".to_string(),
                    MediaQuery::Print => "print".to_string(),
                    MediaQuery::Other(other) => format!("other:{other}"),
                });
            }
        }
        for expected in [
            "max-width:560",
            "max-width:640",
            "max-width:900",
            "reduced-motion",
            "print",
        ] {
            assert!(kinds.contains(expected), "{expected} 缺失：{kinds:?}");
        }
    }

    #[test]
    fn component_class_inventory() {
        let mut classes: BTreeSet<&str> = BTreeSet::new();
        for rule in &sheet().rules {
            for selector in &rule.selectors {
                for part in &selector.parts {
                    for class in &part.classes {
                        if class.starts_with("f-") {
                            classes.insert(class.as_str());
                        }
                    }
                }
            }
        }
        assert_eq!(classes.len(), 250, "f- 类清单变化，需同步组件实现");
        assert!(classes.contains("f-card"));
        assert!(classes.contains("f-btn"));
        assert!(classes.contains("f-metric"));
        assert!(classes.contains("f-table"));
    }

    #[test]
    fn raw_and_text_helpers_agree() {
        let t = tokens();
        let raw = t.raw("--f-radius", &TokenScope::LIGHT).unwrap();
        assert_eq!(to_text(raw), "12px");
        assert_eq!(
            t.resolve_text("--f-radius", &TokenScope::LIGHT).as_deref(),
            Some("12px")
        );
    }
}
