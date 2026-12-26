//! 角色映射：显式 `role` 属性 → 标签 → FolioUI 组件类 → 通用兜底。

use folio_style::{NodeId, Tree};

/// UIA 控件类型 id（与 `UIA_*ControlTypeId` 常量一致）。
pub mod control_type {
    pub const BUTTON: i32 = 50000;
    pub const CHECK_BOX: i32 = 50002;
    pub const COMBO_BOX: i32 = 50003;
    pub const EDIT: i32 = 50004;
    pub const HYPERLINK: i32 = 50005;
    pub const IMAGE: i32 = 50006;
    pub const LIST_ITEM: i32 = 50007;
    pub const LIST: i32 = 50008;
    pub const MENU: i32 = 50009;
    pub const MENU_ITEM: i32 = 50011;
    pub const PROGRESS_BAR: i32 = 50012;
    pub const RADIO_BUTTON: i32 = 50013;
    pub const SCROLL_BAR: i32 = 50014;
    pub const SLIDER: i32 = 50015;
    pub const STATUS_BAR: i32 = 50017;
    pub const TAB: i32 = 50018;
    pub const TAB_ITEM: i32 = 50019;
    pub const TEXT: i32 = 50020;
    pub const TOOL_TIP: i32 = 50022;
    pub const CUSTOM: i32 = 50025;
    pub const GROUP: i32 = 50026;
    pub const DATA_ITEM: i32 = 50029;
    pub const DOCUMENT: i32 = 50030;
    pub const PANE: i32 = 50033;
    pub const HEADER_ITEM: i32 = 50035;
    pub const TABLE: i32 = 50036;
}

/// 无障碍角色。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Button,
    CheckBox,
    RadioButton,
    Edit,
    ComboBox,
    List,
    ListItem,
    Tab,
    TabItem,
    Table,
    Row,
    DataItem,
    HeaderItem,
    Hyperlink,
    Text,
    Image,
    ProgressBar,
    Slider,
    Group,
    Pane,
    Menu,
    MenuItem,
    ToolTip,
    StatusBar,
    ScrollBar,
    Document,
    Custom,
}

impl Role {
    /// 对应的 UIA 控件类型 id。
    pub fn control_type(self) -> i32 {
        use control_type as id;
        match self {
            Self::Button => id::BUTTON,
            Self::CheckBox => id::CHECK_BOX,
            Self::RadioButton => id::RADIO_BUTTON,
            Self::Edit => id::EDIT,
            Self::ComboBox => id::COMBO_BOX,
            Self::List => id::LIST,
            Self::ListItem => id::LIST_ITEM,
            Self::Tab => id::TAB,
            Self::TabItem => id::TAB_ITEM,
            Self::Table => id::TABLE,
            // UIA 没有独立的行控件类型，行按自定义控件暴露。
            Self::Row => id::CUSTOM,
            Self::DataItem => id::DATA_ITEM,
            Self::HeaderItem => id::HEADER_ITEM,
            Self::Hyperlink => id::HYPERLINK,
            Self::Text => id::TEXT,
            Self::Image => id::IMAGE,
            Self::ProgressBar => id::PROGRESS_BAR,
            Self::Slider => id::SLIDER,
            Self::Group => id::GROUP,
            Self::Pane => id::PANE,
            Self::Menu => id::MENU,
            Self::MenuItem => id::MENU_ITEM,
            Self::ToolTip => id::TOOL_TIP,
            Self::StatusBar => id::STATUS_BAR,
            Self::ScrollBar => id::SCROLL_BAR,
            Self::Document => id::DOCUMENT,
            Self::Custom => id::CUSTOM,
        }
    }

    /// 名称是否取自元素内容（按钮、链接、单元格……）。
    pub fn name_from_content(self) -> bool {
        matches!(
            self,
            Self::Button
                | Self::Hyperlink
                | Self::TabItem
                | Self::MenuItem
                | Self::ListItem
                | Self::HeaderItem
                | Self::DataItem
                | Self::Text
        )
    }

    /// 是否作为控件元素暴露（纯内容 / 纯结构元素只算内容元素）。
    pub fn is_control(self) -> bool {
        !matches!(self, Self::Text | Self::Group | Self::Pane | Self::Document)
    }
}

/// 显式 `role` 属性的解析结果。
enum AriaRole {
    Role(Role),
    /// `presentation` / `none`：不进入无障碍树。
    Hidden,
    /// 不认识的角色：继续按标签推断。
    Unknown,
}

fn aria_role(value: &str) -> AriaRole {
    let role = match value.trim().to_ascii_lowercase().as_str() {
        "presentation" | "none" => return AriaRole::Hidden,
        "button" => Role::Button,
        "checkbox" | "switch" => Role::CheckBox,
        "radio" => Role::RadioButton,
        "textbox" | "searchbox" => Role::Edit,
        "combobox" => Role::ComboBox,
        "listbox" | "list" => Role::List,
        "listitem" | "option" => Role::ListItem,
        "tab" => Role::TabItem,
        "tablist" => Role::Tab,
        "table" | "grid" | "treegrid" => Role::Table,
        "row" => Role::Row,
        "cell" | "gridcell" => Role::DataItem,
        "columnheader" | "rowheader" => Role::HeaderItem,
        "link" => Role::Hyperlink,
        "img" | "image" => Role::Image,
        "progressbar" => Role::ProgressBar,
        "slider" | "spinbutton" => Role::Slider,
        "menu" | "menubar" => Role::Menu,
        "menuitem" | "menuitemcheckbox" | "menuitemradio" => Role::MenuItem,
        "tooltip" => Role::ToolTip,
        "status" => Role::StatusBar,
        "scrollbar" => Role::ScrollBar,
        "document" | "main" | "application" => Role::Document,
        "group" | "region" | "toolbar" | "radiogroup" | "tabpanel" => Role::Group,
        "heading" => Role::Text,
        _ => return AriaRole::Unknown,
    };
    AriaRole::Role(role)
}

fn input_role(tree: &Tree, node: NodeId) -> Role {
    match tree.attr(node, "type").unwrap_or("text").to_ascii_lowercase().as_str() {
        "checkbox" => Role::CheckBox,
        "radio" => Role::RadioButton,
        "range" => Role::Slider,
        // 点击后弹宿主对话框（取色器 / 文件选择），按可激活按钮暴露。
        "button" | "submit" | "reset" | "file" | "color" => Role::Button,
        _ => Role::Edit,
    }
}

/// 标签本身能确定的角色；返回 `None` 表示交给类名或兜底规则。
fn tag_role(tree: &Tree, node: NodeId) -> Option<Role> {
    let tag = tree.node(node).tag.as_str();
    Some(match tag {
        "a" | "area" if tree.attr(node, "href").is_some() => Role::Hyperlink,
        "button" | "summary" => Role::Button,
        "input" => input_role(tree, node),
        "textarea" => Role::Edit,
        "select" => Role::ComboBox,
        "option" => Role::ListItem,
        "ul" | "ol" => Role::List,
        "li" => Role::ListItem,
        "table" => Role::Table,
        "tr" => Role::Row,
        "td" => Role::DataItem,
        "th" => Role::HeaderItem,
        "progress" | "meter" => Role::ProgressBar,
        "img" | "svg" => Role::Image,
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => Role::Text,
        "main" => Role::Document,
        "nav" | "header" | "footer" | "section" | "article" | "aside" | "form" | "fieldset"
        | "dialog" | "thead" | "tbody" | "tfoot" => Role::Group,
        _ => return None,
    })
}

/// FolioUI 用 `div` 搭出来的组件：类名能补上标签推断不出来的角色。
fn class_role(tree: &Tree, node: NodeId) -> Option<Role> {
    const MAP: &[(&str, Role)] = &[
        ("f-btn", Role::Button),
        ("f-switch", Role::CheckBox),
        ("f-tabs", Role::Tab),
        ("f-tabs__tab", Role::TabItem),
        ("f-collapse__head", Role::Button),
        ("f-progress", Role::ProgressBar),
        ("f-menu", Role::Menu),
        ("f-menu__item", Role::MenuItem),
        ("f-table", Role::Table),
        ("f-tooltip", Role::ToolTip),
        ("f-toast", Role::StatusBar),
    ];
    MAP.iter()
        .find(|(class, _)| tree.has_class(node, class))
        .map(|(_, role)| *role)
}

/// 元素是否只含文本（没有元素子节点）且文本非空。
fn is_text_leaf(tree: &Tree, node: NodeId) -> bool {
    let mut has_text = false;
    for &child in tree.children(node) {
        if tree.is_element(child) {
            return false;
        }
        if !tree.node(child).text.trim().is_empty() {
            has_text = true;
        }
    }
    has_text
}

/// 推断节点角色；`None` 表示该节点不进入无障碍树。
pub fn role_of(tree: &Tree, node: NodeId) -> Option<Role> {
    if node >= tree.len() || !tree.is_element(node) {
        return None;
    }
    if let Some(role) = tree.attr(node, "role") {
        match aria_role(role) {
            AriaRole::Role(role) => return Some(role),
            AriaRole::Hidden => return None,
            AriaRole::Unknown => {}
        }
    }
    if let Some(role) = tag_role(tree, node) {
        return Some(role);
    }
    if let Some(role) = class_role(tree, node) {
        return Some(role);
    }
    Some(if is_text_leaf(tree, node) {
        Role::Text
    } else {
        Role::Group
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node_with(tag: &str, class: Option<&str>) -> (Tree, NodeId) {
        let mut tree = Tree::new();
        let node = tree.element(tag);
        if let Some(class) = class {
            tree.class(node, class);
        }
        (tree, node)
    }

    #[test]
    fn explicit_role_wins() {
        let (mut tree, node) = node_with("div", None);
        tree.set_attr(node, "role", "button");
        assert_eq!(role_of(&tree, node), Some(Role::Button));
        tree.set_attr(node, "role", "SWITCH");
        assert_eq!(role_of(&tree, node), Some(Role::CheckBox));
    }

    #[test]
    fn presentational_role_is_not_exposed() {
        let (mut tree, node) = node_with("div", None);
        tree.set_attr(node, "role", "presentation");
        assert_eq!(role_of(&tree, node), None);
    }

    #[test]
    fn unknown_role_falls_back_to_tag() {
        let (mut tree, node) = node_with("button", None);
        tree.set_attr(node, "role", "banana");
        assert_eq!(role_of(&tree, node), Some(Role::Button));
    }

    #[test]
    fn input_types_map_to_controls() {
        let (mut tree, node) = node_with("input", None);
        for (kind, expected) in [
            ("checkbox", Role::CheckBox),
            ("radio", Role::RadioButton),
            ("range", Role::Slider),
            ("color", Role::Button),
            ("submit", Role::Button),
            ("search", Role::Edit),
        ] {
            tree.set_attr(node, "type", kind);
            assert_eq!(role_of(&tree, node), Some(expected), "{kind}");
        }
    }

    #[test]
    fn anchor_needs_href() {
        let (mut tree, node) = node_with("a", None);
        let text = tree.text("文档");
        tree.append(node, text);
        assert_eq!(role_of(&tree, node), Some(Role::Text), "无 href 的链接退化为文本");
        tree.set_attr(node, "href", "#");
        assert_eq!(role_of(&tree, node), Some(Role::Hyperlink));
    }

    #[test]
    fn folio_classes_fill_in_div_components() {
        let (tree, node) = node_with("div", Some("f-btn"));
        assert_eq!(role_of(&tree, node), Some(Role::Button));
        let (tree, node) = node_with("div", Some("f-tabs__tab"));
        assert_eq!(role_of(&tree, node), Some(Role::TabItem));
    }

    #[test]
    fn plain_containers_and_text_leaves() {
        let (mut tree, node) = node_with("div", None);
        let child = tree.element("span");
        tree.append(node, child);
        assert_eq!(role_of(&tree, node), Some(Role::Group));

        let (mut tree, node) = node_with("div", None);
        let text = tree.text("  你好 ");
        tree.append(node, text);
        assert_eq!(role_of(&tree, node), Some(Role::Text));
    }

    #[test]
    fn control_types_match_uia_ids() {
        assert_eq!(Role::Button.control_type(), 50000);
        assert_eq!(Role::Text.control_type(), 50020);
        assert_eq!(Role::Row.control_type(), 50025);
        assert!(Role::Button.is_control());
        assert!(!Role::Text.is_control());
        assert!(Role::Button.name_from_content());
        assert!(!Role::Group.name_from_content());
    }

    #[test]
    fn out_of_range_and_text_nodes_are_skipped() {
        let (mut tree, _) = node_with("div", None);
        assert_eq!(role_of(&tree, 99), None);
        let text = tree.text("x");
        assert_eq!(role_of(&tree, text), None);
    }
}
