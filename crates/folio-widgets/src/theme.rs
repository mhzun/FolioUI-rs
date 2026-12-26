//! 主题 / 密度 / 品牌：把偏好写进节点树。
//!
//! 对应 `Folio.theme.set` / `Folio.theme.toggle` / `Folio.density.set` /
//! `Folio.brand.set` / `Folio.brand.reset`：
//!
//! - 主题写 `data-folio-theme`；切主题的那一帧给根元素加 `f-theme-switching`
//!   （CSS 用它关掉过渡），两帧后移除；
//! - 密度写 `data-f-density`，`default` 直接移除属性；
//! - 品牌把 [`folio_tokens::apply_brand`] 的 11 个自定义属性写进根元素的内联样式，
//!   主题变化时重新派生（深色换一套 alpha 与 ink）。

use folio_style::{NodeId, Tree};
use folio_tokens::{
    apply_brand, brand_export, normalize_brand, BrandEntry, BrandInput, Preferences, BRAND_TOKENS,
};

/// 浅色主题名。
pub const THEME_LIGHT: &str = "light";
/// 深色主题名。
pub const THEME_DARK: &str = "dark";
/// 默认密度名。
pub const DENSITY_DEFAULT: &str = "default";

/// 主题 / 密度 / 品牌的状态机。
#[derive(Debug, Clone, PartialEq)]
pub struct ThemeController {
    theme: String,
    density: Option<String>,
    brand: Option<BrandEntry>,
    /// `f-theme-switching` 还剩几帧。
    switching_frames: u8,
}

impl Default for ThemeController {
    fn default() -> Self {
        Self::new()
    }
}

impl ThemeController {
    /// 初始状态：浅色、默认密度、无自定义品牌。
    pub fn new() -> Self {
        Self {
            theme: THEME_LIGHT.to_string(),
            density: None,
            brand: None,
            switching_frames: 0,
        }
    }

    /// 当前主题名。
    pub fn theme(&self) -> &str {
        &self.theme
    }

    /// 当前密度名（默认密度为 `None`）。
    pub fn density(&self) -> Option<&str> {
        self.density.as_deref()
    }

    /// 当前品牌条目。
    pub fn brand(&self) -> Option<&BrandEntry> {
        self.brand.as_ref()
    }

    /// 是否处于「关掉过渡」的那两帧。
    pub fn is_switching(&self) -> bool {
        self.switching_frames > 0
    }

    /// 切主题；返回是否真的变了（主题没变不动树）。
    pub fn set_theme(&mut self, tree: &mut Tree, root: NodeId, name: &str) -> bool {
        if self.theme == name {
            return false;
        }
        self.theme = name.to_string();
        tree.set_attr(root, "data-folio-theme", name);
        tree.class(root, "f-theme-switching");
        self.switching_frames = 2;
        // 主题换了，品牌的 alpha / ink 也要跟着重新派生。
        self.write_brand(tree, root);
        true
    }

    /// 浅色 ⇄ 深色。
    pub fn toggle(&mut self, tree: &mut Tree, root: NodeId) -> bool {
        let next = if self.theme == THEME_DARK {
            THEME_LIGHT
        } else {
            THEME_DARK
        };
        self.set_theme(tree, root, next)
    }

    /// 设密度；`default` / 空串表示默认密度（移除属性）。返回是否真的变了。
    pub fn set_density(&mut self, tree: &mut Tree, root: NodeId, name: &str) -> bool {
        let next = if name.is_empty() || name == DENSITY_DEFAULT {
            None
        } else {
            Some(name.to_string())
        };
        if self.density == next {
            return false;
        }
        self.density = next;
        match &self.density {
            Some(density) => {
                tree.set_attr(root, "data-f-density", density);
            }
            None => {
                tree.remove_attr(root, "data-f-density");
            }
        }
        true
    }

    /// 设品牌；颜色解析失败返回 `false`（与原版 `brand.set` 返回 `null` 一致）。
    pub fn set_brand(
        &mut self,
        tree: &mut Tree,
        root: NodeId,
        input: &BrandInput,
        ink: Option<&str>,
        aa: bool,
        name: &str,
    ) -> bool {
        let Some(mut entry) = normalize_brand(input, ink, aa) else {
            return false;
        };
        entry.name = name.to_string();
        self.brand = Some(entry);
        self.write_brand(tree, root);
        true
    }

    /// 恢复 CSS 默认主色。
    pub fn reset_brand(&mut self, tree: &mut Tree, root: NodeId) {
        self.brand = None;
        for token in BRAND_TOKENS {
            tree.remove_inline_property(root, token);
        }
    }

    /// 每帧调用：`f-theme-switching` 两帧后移除。返回是否改了树。
    pub fn tick(&mut self, tree: &mut Tree, root: NodeId) -> bool {
        if self.switching_frames == 0 {
            return false;
        }
        self.switching_frames -= 1;
        if self.switching_frames == 0 {
            tree.remove_class(root, "f-theme-switching");
            return true;
        }
        false
    }

    /// 把当前状态写进树（启动 / 导入偏好后调用，不触发 `f-theme-switching`）。
    pub fn apply(&self, tree: &mut Tree, root: NodeId) {
        tree.set_attr(root, "data-folio-theme", &self.theme);
        match &self.density {
            Some(density) => {
                tree.set_attr(root, "data-f-density", density);
            }
            None => {
                tree.remove_attr(root, "data-f-density");
            }
        }
        self.write_brand(tree, root);
    }

    /// 导出偏好（持久化用）。
    pub fn export(&self) -> Preferences {
        Preferences {
            theme: Some(self.theme.clone()),
            density: self.density.clone(),
            brand: self
                .brand
                .as_ref()
                .map(|entry| brand_export(entry, &self.theme)),
        }
    }

    /// 导入偏好并写进树；品牌解析失败时丢弃品牌（保留主题 / 密度）。
    pub fn import(&mut self, tree: &mut Tree, root: NodeId, prefs: &Preferences) {
        if let Some(theme) = &prefs.theme {
            self.theme = theme.clone();
        }
        self.density = prefs
            .density
            .clone()
            .filter(|density| !density.is_empty() && density != DENSITY_DEFAULT);
        self.brand = prefs.brand.as_ref().and_then(|export| {
            let input = export.value.clone()?;
            let mut entry = normalize_brand(&input, Some(&export.ink), export.aa)?;
            entry.name = export.name.clone();
            Some(entry)
        });
        self.switching_frames = 0;
        self.apply(tree, root);
    }

    fn is_dark(&self) -> bool {
        self.theme == THEME_DARK
    }

    fn write_brand(&self, tree: &mut Tree, root: NodeId) {
        match &self.brand {
            Some(entry) => {
                for (name, value) in apply_brand(entry, self.is_dark()) {
                    tree.set_inline_property(root, &name, &value);
                }
            }
            None => {
                for token in BRAND_TOKENS {
                    tree.remove_inline_property(root, token);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_style::{Environment, StyleEngine};

    fn new_tree() -> (Tree, NodeId) {
        let mut tree = Tree::new();
        let root = tree.element("div");
        tree.set_root(root);
        (tree, root)
    }

    fn inline(tree: &Tree, root: NodeId, name: &str) -> Option<String> {
        tree.node(root)
            .inline_style
            .iter()
            .find(|declaration| declaration.property.eq_ignore_ascii_case(name))
            .map(value_text)
    }

    /// 把声明的值 token 还原成 CSS 文本（测试里断言用）。
    fn value_text(declaration: &folio_css::Declaration) -> String {
        use folio_css::Token;
        let mut out = String::new();
        for token in &declaration.value {
            match token {
                Token::Ident(name) => out.push_str(name),
                Token::Function(name) => {
                    out.push_str(name);
                    out.push('(');
                }
                Token::AtKeyword(name) => {
                    out.push('@');
                    out.push_str(name);
                }
                Token::Hash(name) => {
                    out.push('#');
                    out.push_str(name);
                }
                Token::Str(text) => out.push_str(text),
                Token::Url(url) => {
                    out.push_str("url(");
                    out.push_str(url);
                    out.push(')');
                }
                Token::Number(value) => out.push_str(&format!("{value}")),
                Token::Percentage(value) => {
                    out.push_str(&format!("{value}"));
                    out.push('%');
                }
                Token::Dimension(value, unit) => {
                    out.push_str(&format!("{value}"));
                    out.push_str(unit);
                }
                Token::Whitespace => out.push(' '),
                Token::Colon => out.push(':'),
                Token::Semicolon => out.push(';'),
                Token::Comma => out.push(','),
                Token::LParen => out.push('('),
                Token::RParen => out.push(')'),
                Token::LBracket => out.push('['),
                Token::RBracket => out.push(']'),
                Token::LBrace => out.push('{'),
                Token::RBrace => out.push('}'),
                Token::Delim(ch) => out.push(*ch),
                Token::Eof => {}
            }
        }
        out
    }

    #[test]
    fn theme_switch_adds_the_switching_class_for_two_frames() {
        let (mut tree, root) = new_tree();
        let mut controller = ThemeController::new();
        assert!(controller.set_theme(&mut tree, root, THEME_DARK));
        assert_eq!(tree.attr(root, "data-folio-theme"), Some(THEME_DARK));
        assert!(tree.has_class(root, "f-theme-switching"));
        assert!(controller.is_switching());

        // 主题没变：不动树
        assert!(!controller.set_theme(&mut tree, root, THEME_DARK));

        assert!(!controller.tick(&mut tree, root), "第一帧还不移除");
        assert!(tree.has_class(root, "f-theme-switching"));
        assert!(controller.tick(&mut tree, root), "第二帧移除");
        assert!(!tree.has_class(root, "f-theme-switching"));
        assert!(!controller.tick(&mut tree, root), "之后不再改树");
    }

    #[test]
    fn toggle_flips_between_light_and_dark() {
        let (mut tree, root) = new_tree();
        let mut controller = ThemeController::new();
        assert!(controller.toggle(&mut tree, root));
        assert_eq!(controller.theme(), THEME_DARK);
        assert!(controller.toggle(&mut tree, root));
        assert_eq!(controller.theme(), THEME_LIGHT);
        assert_eq!(tree.attr(root, "data-folio-theme"), Some(THEME_LIGHT));
    }

    #[test]
    fn density_default_removes_the_attribute() {
        let (mut tree, root) = new_tree();
        let mut controller = ThemeController::new();
        assert!(controller.set_density(&mut tree, root, "compact"));
        assert_eq!(tree.attr(root, "data-f-density"), Some("compact"));
        assert!(!controller.set_density(&mut tree, root, "compact"));
        assert!(controller.set_density(&mut tree, root, DENSITY_DEFAULT));
        assert_eq!(tree.attr(root, "data-f-density"), None);
        assert_eq!(controller.density(), None);
    }

    #[test]
    fn brand_writes_all_tokens_and_follows_the_theme() {
        let (mut tree, root) = new_tree();
        let mut controller = ThemeController::new();
        assert!(controller.set_brand(
            &mut tree,
            root,
            &BrandInput::Single("#3b82f6".into()),
            None,
            false,
            "blue"
        ));
        let written: Vec<String> = tree.node(root).inline_style.iter().map(|d| d.property.clone()).collect();
        for token in BRAND_TOKENS {
            assert!(written.iter().any(|name| name == token), "缺 {token}");
        }
        let light_soft = inline(&tree, root, "--f-brand-soft").unwrap_or_default();
        assert!(light_soft.contains("0.12"), "{light_soft}");

        // 切深色：同一批属性换成深色那一套 alpha
        controller.set_theme(&mut tree, root, THEME_DARK);
        let dark_soft = inline(&tree, root, "--f-brand-soft").unwrap_or_default();
        assert!(dark_soft.contains("0.18"), "{dark_soft}");
        assert_eq!(
            tree.node(root).inline_style.len(),
            BRAND_TOKENS.len(),
            "同名属性应覆盖而不是追加"
        );
    }

    #[test]
    fn reset_brand_removes_every_token() {
        let (mut tree, root) = new_tree();
        let mut controller = ThemeController::new();
        controller.set_brand(
            &mut tree,
            root,
            &BrandInput::Single("#10b981".into()),
            None,
            false,
            "green",
        );
        controller.reset_brand(&mut tree, root);
        assert!(tree.node(root).inline_style.is_empty());
        assert!(controller.brand().is_none());
    }

    #[test]
    fn unparsable_brand_is_rejected() {
        let (mut tree, root) = new_tree();
        let mut controller = ThemeController::new();
        assert!(!controller.set_brand(
            &mut tree,
            root,
            &BrandInput::Single("不是颜色".into()),
            None,
            false,
            ""
        ));
        assert!(controller.brand().is_none());
        assert!(tree.node(root).inline_style.is_empty());
    }

    #[test]
    fn export_import_round_trips() {
        let (mut tree, root) = new_tree();
        let mut controller = ThemeController::new();
        controller.set_theme(&mut tree, root, THEME_DARK);
        controller.set_density(&mut tree, root, "compact");
        controller.set_brand(
            &mut tree,
            root,
            &BrandInput::Pair("#ef8a2b".into(), "#dc6a12".into()),
            Some("#ffffff"),
            true,
            "orange",
        );

        let prefs = controller.export();
        let json = prefs.to_json();
        let parsed = Preferences::from_json(&json).expect("偏好往返");

        let (mut other_tree, other_root) = new_tree();
        let mut restored = ThemeController::new();
        restored.import(&mut other_tree, other_root, &parsed);
        assert_eq!(restored.theme(), THEME_DARK);
        assert_eq!(restored.density(), Some("compact"));
        assert_eq!(
            restored.brand().map(|entry| entry.name.clone()),
            Some("orange".to_string())
        );
        assert_eq!(other_tree.attr(other_root, "data-folio-theme"), Some(THEME_DARK));
        assert_eq!(other_tree.attr(other_root, "data-f-density"), Some("compact"));
        assert_eq!(
            inline(&other_tree, other_root, "--f-btn-primary-ink").as_deref(),
            Some("#ffffff")
        );
        assert_eq!(restored.export(), prefs);
    }

    #[test]
    fn inline_brand_tokens_feed_var_resolution() {
        // 根元素内联的自定义属性要能被后代 `var()` 解析到。
        let (mut tree, root) = new_tree();
        let child = tree.element("div");
        tree.set_style(child, "color: var(--f-brand);");
        tree.append(root, child);
        tree.set_root(root);

        let mut controller = ThemeController::new();
        controller.set_brand(
            &mut tree,
            root,
            &BrandInput::Single("#3b82f6".into()),
            None,
            false,
            "blue",
        );

        let engine = StyleEngine::new(folio_tokens::tokens(), &[folio_tokens::sheet()]);
        let styled = engine.compute(&tree, &Environment::default());
        let color = styled[child].style.color;
        let expected = folio_values::parse_color("#3b82f6")
            .and_then(|value| value.rgba())
            .expect("解析");
        assert_eq!(color, expected);
    }
}
