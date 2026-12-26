//! UIA provider：把 [`A11yTree`] 暴露成 `IRawElementProviderSimple` / `Fragment` / `FragmentRoot`。
//!
//! 一个 `Provider` 对象同时实现全部接口；`GetPatternProvider` 只在节点声明支持该模式时
//! 才返回自身，否则返回空接口指针（UIA 约定）。所有「没有元素」的情况同样返回空指针——
//! UIA 负责判空，所以这些空接口不能被 Rust 侧 drop。

use std::sync::Arc;

use folio_style::NodeId;
use windows::core::{implement, BOOL, BSTR, IUnknown, IUnknownImpl, Interface, PCWSTR, HRESULT};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::Ole::{SafeArrayCreateVector, SafeArrayDestroy, SafeArrayPutElement};
use windows::Win32::System::Variant::{VARIANT, VT_I4};
use windows::Win32::UI::Accessibility::{
    ExpandCollapseState, ExpandCollapseState_Collapsed, ExpandCollapseState_Expanded,
    ExpandCollapseState_LeafNode, IExpandCollapseProvider, IExpandCollapseProvider_Impl,
    IInvokeProvider, IInvokeProvider_Impl, IRangeValueProvider, IRangeValueProvider_Impl,
    IRawElementProviderFragment, IRawElementProviderFragmentRoot,
    IRawElementProviderFragmentRoot_Impl, IRawElementProviderFragment_Impl,
    IRawElementProviderSimple, IRawElementProviderSimple_Impl, IScrollProvider, IScrollProvider_Impl,
    ISelectionItemProvider, ISelectionItemProvider_Impl, IToggleProvider, IToggleProvider_Impl,
    IValueProvider, IValueProvider_Impl, NavigateDirection, NavigateDirection_FirstChild,
    NavigateDirection_LastChild, NavigateDirection_NextSibling, NavigateDirection_Parent,
    NavigateDirection_PreviousSibling, ProviderOptions, ProviderOptions_ServerSideProvider,
    ScrollAmount, ScrollAmount_LargeDecrement, ScrollAmount_LargeIncrement, ScrollAmount_NoAmount,
    ScrollAmount_SmallDecrement, ScrollAmount_SmallIncrement, StructureChangeType, ToggleState,
    ToggleState_Indeterminate, ToggleState_Off, ToggleState_On, UiaRect,
    UiaHostProviderFromHwnd, UiaRaiseAutomationEvent, UiaRaiseAutomationPropertyChangedEvent,
    UiaRaiseStructureChangedEvent, UiaReturnRawElementProvider, UIA_AutomationIdPropertyId,
    UIA_ClassNamePropertyId, UIA_ControlTypePropertyId,
    UIA_ExpandCollapseExpandCollapseStatePropertyId, UIA_ExpandCollapsePatternId, UIA_EVENT_ID,
    UIA_HelpTextPropertyId,
    UIA_InvokePatternId, UIA_IsContentElementPropertyId, UIA_IsControlElementPropertyId,
    UIA_IsEnabledPropertyId, UIA_IsOffscreenPropertyId, UIA_NamePropertyId, UIA_PATTERN_ID,
    UIA_PROPERTY_ID, UIA_RangeValueIsReadOnlyPropertyId, UIA_RangeValueMaximumPropertyId,
    UIA_RangeValueMinimumPropertyId, UIA_RangeValuePatternId, UIA_RangeValueValuePropertyId,
    UIA_ScrollPatternId, UIA_SelectionItemIsSelectedPropertyId, UIA_SelectionItemPatternId,
    UIA_TogglePatternId, UIA_ToggleToggleStatePropertyId, UIA_ValueIsReadOnlyPropertyId,
    UIA_ValuePatternId, UIA_ValueValuePropertyId, UIA_E_ELEMENTNOTAVAILABLE,
    UIA_E_INVALIDOPERATION, UIA_E_NOTSUPPORTED, UiaRootObjectId,
};

use crate::tree::{A11yNode, A11yTree, Checked};

/// 一次滚动请求的步进（与 UIA `ScrollAmount` 一一对应）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollStep {
    None,
    LargeDecrement,
    SmallDecrement,
    SmallIncrement,
    LargeIncrement,
}

fn step_of(amount: ScrollAmount) -> ScrollStep {
    if amount == ScrollAmount_NoAmount {
        ScrollStep::None
    } else if amount == ScrollAmount_LargeDecrement {
        ScrollStep::LargeDecrement
    } else if amount == ScrollAmount_SmallDecrement {
        ScrollStep::SmallDecrement
    } else if amount == ScrollAmount_SmallIncrement {
        ScrollStep::SmallIncrement
    } else if amount == ScrollAmount_LargeIncrement {
        ScrollStep::LargeIncrement
    } else {
        ScrollStep::None
    }
}

/// 宿主对 UIA 动作的响应。默认全部空实现，宿主按需覆盖。
pub trait A11yActions: Send + Sync {
    /// 激活（按钮 / 链接 / 菜单项）。
    fn invoke(&self, _node: NodeId) {}
    /// 写入文本值。
    fn set_value(&self, _node: NodeId, _value: &str) {}
    /// 切换勾选。
    fn toggle(&self, _node: NodeId) {}
    /// 写入范围值。
    fn set_range_value(&self, _node: NodeId, _value: f64) {}
    /// 展开 / 折叠。
    fn set_expanded(&self, _node: NodeId, _expanded: bool) {}
    /// 按步进滚动。
    fn scroll(&self, _node: NodeId, _horizontal: ScrollStep, _vertical: ScrollStep) {}
    /// 按百分比滚动（`-1.0` 表示该方向不变）。
    fn set_scroll_percent(&self, _node: NodeId, _horizontal: f64, _vertical: f64) {}
    /// 选中。
    fn select(&self, _node: NodeId) {}
    /// 追加到选区。
    fn add_to_selection(&self, _node: NodeId) {}
    /// 从选区移除。
    fn remove_from_selection(&self, _node: NodeId) {}
    /// 移动焦点。
    fn set_focus(&self, _node: NodeId) {}
}

/// 什么都不做的动作实现（测试 / 只读宿主用）。
#[derive(Debug, Default, Clone, Copy)]
pub struct NoActions;

impl A11yActions for NoActions {}

/// 空接口指针：UIA 约定「没有元素 / 不支持」时返回它。
fn null_unknown() -> IUnknown {
    // SAFETY: 只是把空指针包成接口值，调用方（UIA）判空后不会用它，Rust 侧也不能 drop。
    unsafe { IUnknown::from_raw(std::ptr::null_mut()) }
}

fn null_fragment() -> IRawElementProviderFragment {
    // SAFETY: 同 [`null_unknown`]。
    unsafe { IRawElementProviderFragment::from_raw(std::ptr::null_mut()) }
}

fn null_simple() -> IRawElementProviderSimple {
    // SAFETY: 同 [`null_unknown`]。
    unsafe { IRawElementProviderSimple::from_raw(std::ptr::null_mut()) }
}

fn element_unavailable() -> windows::core::Error {
    windows::core::Error::from_hresult(HRESULT(UIA_E_ELEMENTNOTAVAILABLE as i32))
}

fn not_supported() -> windows::core::Error {
    windows::core::Error::from_hresult(HRESULT(UIA_E_NOTSUPPORTED as i32))
}

fn invalid_operation() -> windows::core::Error {
    windows::core::Error::from_hresult(HRESULT(UIA_E_INVALIDOPERATION as i32))
}

/// 以 NUL 结尾的 UTF-16 指针转字符串。
fn wide_to_string(value: &PCWSTR) -> String {
    // SAFETY: UIA 传入的 PCWSTR 以 NUL 结尾，调用期间缓冲区有效。
    unsafe {
        let mut len = 0usize;
        while *value.0.add(len) != 0 {
            len += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(value.0, len))
    }
}

fn percent(offset: f32, max: f32) -> f64 {
    if max <= 0.0 {
        -1.0
    } else {
        f64::from((offset / max).clamp(0.0, 1.0) * 100.0)
    }
}

fn view_size(view: f32, max: f32) -> f64 {
    let content = view + max;
    if content <= 0.0 {
        100.0
    } else {
        f64::from((view / content).clamp(0.0, 1.0) * 100.0)
    }
}

/// 一个节点的 UIA provider。
#[implement(
    IRawElementProviderSimple,
    IRawElementProviderFragment,
    IRawElementProviderFragmentRoot,
    IInvokeProvider,
    IValueProvider,
    IToggleProvider,
    IRangeValueProvider,
    IExpandCollapseProvider,
    IScrollProvider,
    ISelectionItemProvider
)]
pub struct Provider {
    snapshot: Arc<A11yTree>,
    index: usize,
    is_root: bool,
    /// 宿主窗口句柄（`0` 表示没有宿主窗口）。
    window: isize,
    /// 窗口客户区左上角的屏幕坐标。
    origin: (f64, f64),
    actions: Arc<dyn A11yActions>,
}

impl Provider {
    fn node(&self) -> Option<&A11yNode> {
        self.snapshot.nodes.get(self.index)
    }

    /// 指向同一快照里另一个节点的 provider。
    fn object(&self, index: usize, is_root: bool) -> Self {
        Self {
            snapshot: Arc::clone(&self.snapshot),
            index,
            is_root,
            window: self.window,
            origin: self.origin,
            actions: Arc::clone(&self.actions),
        }
    }

    fn node_or_err(&self) -> windows::core::Result<&A11yNode> {
        self.node().ok_or_else(element_unavailable)
    }

    /// 按 UIA 方向找相邻节点。
    fn neighbor(&self, node: &A11yNode, direction: NavigateDirection) -> Option<usize> {
        if direction == NavigateDirection_Parent {
            return node.parent;
        }
        if direction == NavigateDirection_FirstChild {
            return node.children.first().copied();
        }
        if direction == NavigateDirection_LastChild {
            return node.children.last().copied();
        }
        let parent = node.parent?;
        let children = &self.snapshot.nodes.get(parent)?.children;
        let position = children.iter().position(|&child| child == self.index)?;
        if direction == NavigateDirection_NextSibling {
            children.get(position + 1).copied()
        } else if direction == NavigateDirection_PreviousSibling {
            position
                .checked_sub(1)
                .and_then(|index| children.get(index).copied())
        } else {
            None
        }
    }
}

impl IRawElementProviderSimple_Impl for Provider_Impl {
    fn ProviderOptions(&self) -> windows::core::Result<ProviderOptions> {
        Ok(ProviderOptions_ServerSideProvider)
    }

    fn GetPatternProvider(&self, patternid: UIA_PATTERN_ID) -> windows::core::Result<IUnknown> {
        let node = self.node_or_err()?;
        let supported = if patternid == UIA_InvokePatternId {
            node.patterns.invoke
        } else if patternid == UIA_ValuePatternId {
            node.patterns.value
        } else if patternid == UIA_RangeValuePatternId {
            node.patterns.range_value
        } else if patternid == UIA_ScrollPatternId {
            node.patterns.scroll
        } else if patternid == UIA_ExpandCollapsePatternId {
            node.patterns.expand_collapse
        } else if patternid == UIA_SelectionItemPatternId {
            node.patterns.selection_item
        } else if patternid == UIA_TogglePatternId {
            node.patterns.toggle
        } else {
            false
        };
        if !supported {
            return Ok(null_unknown());
        }
        Ok(self.to_object().into_interface::<IUnknown>())
    }

    fn GetPropertyValue(&self, propertyid: UIA_PROPERTY_ID) -> windows::core::Result<VARIANT> {
        let node = self.node_or_err()?;
        let value = if propertyid == UIA_ControlTypePropertyId {
            VARIANT::from(node.role.control_type())
        } else if propertyid == UIA_NamePropertyId {
            VARIANT::from(node.name.as_str())
        } else if propertyid == UIA_IsEnabledPropertyId {
            VARIANT::from(node.enabled)
        } else if propertyid == UIA_AutomationIdPropertyId {
            VARIANT::from(node.automation_id.as_str())
        } else if propertyid == UIA_ClassNamePropertyId {
            VARIANT::from(node.class_name.as_str())
        } else if propertyid == UIA_HelpTextPropertyId {
            VARIANT::from(node.help.as_str())
        } else if propertyid == UIA_IsControlElementPropertyId {
            VARIANT::from(node.role.is_control())
        } else if propertyid == UIA_IsContentElementPropertyId {
            VARIANT::from(true)
        } else if propertyid == UIA_IsOffscreenPropertyId {
            VARIANT::from(node.offscreen)
        } else if propertyid == UIA_ValueValuePropertyId {
            match node.value.as_deref() {
                Some(value) => VARIANT::from(value),
                None => VARIANT::default(),
            }
        } else if propertyid == UIA_ValueIsReadOnlyPropertyId {
            VARIANT::from(node.read_only)
        } else if propertyid == UIA_RangeValueValuePropertyId {
            VARIANT::from(node.range.map_or(0.0, |range| range.value))
        } else if propertyid == UIA_RangeValueIsReadOnlyPropertyId {
            VARIANT::from(node.range.is_some_and(|range| range.read_only))
        } else if propertyid == UIA_RangeValueMinimumPropertyId {
            VARIANT::from(node.range.map_or(0.0, |range| range.min))
        } else if propertyid == UIA_RangeValueMaximumPropertyId {
            VARIANT::from(node.range.map_or(0.0, |range| range.max))
        } else if propertyid == UIA_ExpandCollapseExpandCollapseStatePropertyId {
            VARIANT::from(expand_state(node.expanded).0)
        } else if propertyid == UIA_SelectionItemIsSelectedPropertyId {
            VARIANT::from(node.selected)
        } else if propertyid == UIA_ToggleToggleStatePropertyId {
            VARIANT::from(toggle_state(node.checked).0)
        } else {
            // 不支持的属性返回 VT_EMPTY。
            VARIANT::default()
        };
        Ok(value)
    }

    fn HostRawElementProvider(&self) -> windows::core::Result<IRawElementProviderSimple> {
        if !self.is_root || self.window == 0 {
            return Ok(null_simple());
        }
        // SAFETY: window 是宿主给的真窗口句柄。
        unsafe { UiaHostProviderFromHwnd(HWND(self.window as *mut core::ffi::c_void)) }
    }
}

fn expand_state(expanded: Option<bool>) -> ExpandCollapseState {
    match expanded {
        Some(true) => ExpandCollapseState_Expanded,
        Some(false) => ExpandCollapseState_Collapsed,
        None => ExpandCollapseState_LeafNode,
    }
}

fn toggle_state(checked: Option<Checked>) -> ToggleState {
    match checked {
        Some(Checked::On) => ToggleState_On,
        Some(Checked::Indeterminate) => ToggleState_Indeterminate,
        _ => ToggleState_Off,
    }
}

impl IRawElementProviderFragment_Impl for Provider_Impl {
    fn Navigate(
        &self,
        direction: NavigateDirection,
    ) -> windows::core::Result<IRawElementProviderFragment> {
        let node = self.node_or_err()?;
        let target = self.neighbor(node, direction);
        Ok(match target {
            Some(index) => self.object(index, false).into(),
            None => null_fragment(),
        })
    }

    fn GetRuntimeId(&self) -> windows::core::Result<*mut SAFEARRAY> {
        let _ = self.node_or_err()?;
        let ids = self.snapshot.runtime_id(self.index);
        // SAFETY: 数组由 SafeArrayCreateVector 按 VT_I4 创建并逐元素写入；
        // 写失败时销毁，避免泄漏。
        unsafe {
            let array = SafeArrayCreateVector(VT_I4, 0, ids.len() as u32);
            if array.is_null() {
                return Err(windows::core::Error::from_hresult(HRESULT(
                    0x8007_000E_u32 as i32,
                )));
            }
            for (position, value) in ids.iter().enumerate() {
                let index = position as i32;
                if let Err(error) = SafeArrayPutElement(array, &index, (value as *const i32).cast())
                {
                    let _ = SafeArrayDestroy(array);
                    return Err(error);
                }
            }
            Ok(array)
        }
    }

    fn BoundingRectangle(&self) -> windows::core::Result<UiaRect> {
        let node = self.node_or_err()?;
        Ok(UiaRect {
            left: f64::from(node.rect[0]) + self.origin.0,
            top: f64::from(node.rect[1]) + self.origin.1,
            width: f64::from(node.rect[2]),
            height: f64::from(node.rect[3]),
        })
    }

    fn GetEmbeddedFragmentRoots(&self) -> windows::core::Result<*mut SAFEARRAY> {
        Ok(std::ptr::null_mut())
    }

    fn SetFocus(&self) -> windows::core::Result<()> {
        let node = self.node_or_err()?;
        self.actions.set_focus(node.source);
        Ok(())
    }

    fn FragmentRoot(&self) -> windows::core::Result<IRawElementProviderFragmentRoot> {
        let root = self.snapshot.root.unwrap_or(self.index);
        Ok(self.object(root, true).into())
    }
}

impl IRawElementProviderFragmentRoot_Impl for Provider_Impl {
    fn ElementProviderFromPoint(
        &self,
        x: f64,
        y: f64,
    ) -> windows::core::Result<IRawElementProviderFragment> {
        let local_x = (x - self.origin.0) as f32;
        let local_y = (y - self.origin.1) as f32;
        Ok(match self.snapshot.deepest_at(local_x, local_y) {
            Some(index) => self.object(index, false).into(),
            None => null_fragment(),
        })
    }

    fn GetFocus(&self) -> windows::core::Result<IRawElementProviderFragment> {
        Ok(match self.snapshot.focused_index() {
            Some(index) => self.object(index, false).into(),
            None => null_fragment(),
        })
    }
}

impl IInvokeProvider_Impl for Provider_Impl {
    fn Invoke(&self) -> windows::core::Result<()> {
        let node = self.node_or_err()?;
        if !node.patterns.invoke {
            return Err(not_supported());
        }
        self.actions.invoke(node.source);
        Ok(())
    }
}

impl IValueProvider_Impl for Provider_Impl {
    fn SetValue(&self, val: &PCWSTR) -> windows::core::Result<()> {
        let node = self.node_or_err()?;
        if !node.patterns.value {
            return Err(not_supported());
        }
        if node.read_only {
            return Err(invalid_operation());
        }
        self.actions.set_value(node.source, &wide_to_string(val));
        Ok(())
    }

    fn Value(&self) -> windows::core::Result<BSTR> {
        let node = self.node_or_err()?;
        if !node.patterns.value {
            return Err(not_supported());
        }
        Ok(BSTR::from(node.value.as_deref().unwrap_or("")))
    }

    fn IsReadOnly(&self) -> windows::core::Result<BOOL> {
        let node = self.node_or_err()?;
        Ok(BOOL::from(node.read_only))
    }
}

impl IToggleProvider_Impl for Provider_Impl {
    fn Toggle(&self) -> windows::core::Result<()> {
        let node = self.node_or_err()?;
        if !node.patterns.toggle {
            return Err(not_supported());
        }
        self.actions.toggle(node.source);
        Ok(())
    }

    fn ToggleState(&self) -> windows::core::Result<ToggleState> {
        let node = self.node_or_err()?;
        if !node.patterns.toggle {
            return Err(not_supported());
        }
        Ok(toggle_state(node.checked))
    }
}

impl IRangeValueProvider_Impl for Provider_Impl {
    fn SetValue(&self, val: f64) -> windows::core::Result<()> {
        let node = self.node_or_err()?;
        let Some(range) = node.range else {
            return Err(not_supported());
        };
        if range.read_only {
            return Err(invalid_operation());
        }
        self.actions
            .set_range_value(node.source, val.clamp(range.min, range.max));
        Ok(())
    }

    fn Value(&self) -> windows::core::Result<f64> {
        let node = self.node_or_err()?;
        node.range.map(|range| range.value).ok_or_else(not_supported)
    }

    fn IsReadOnly(&self) -> windows::core::Result<BOOL> {
        let node = self.node_or_err()?;
        Ok(BOOL::from(node.range.is_some_and(|range| range.read_only)))
    }

    fn Maximum(&self) -> windows::core::Result<f64> {
        let node = self.node_or_err()?;
        node.range.map(|range| range.max).ok_or_else(not_supported)
    }

    fn Minimum(&self) -> windows::core::Result<f64> {
        let node = self.node_or_err()?;
        node.range.map(|range| range.min).ok_or_else(not_supported)
    }

    fn LargeChange(&self) -> windows::core::Result<f64> {
        let node = self.node_or_err()?;
        let range = node.range.ok_or_else(not_supported)?;
        Ok(((range.max - range.min) / 10.0).max(range.step))
    }

    fn SmallChange(&self) -> windows::core::Result<f64> {
        let node = self.node_or_err()?;
        node.range.map(|range| range.step).ok_or_else(not_supported)
    }
}

impl IExpandCollapseProvider_Impl for Provider_Impl {
    fn Expand(&self) -> windows::core::Result<()> {
        let node = self.node_or_err()?;
        if !node.patterns.expand_collapse {
            return Err(not_supported());
        }
        self.actions.set_expanded(node.source, true);
        Ok(())
    }

    fn Collapse(&self) -> windows::core::Result<()> {
        let node = self.node_or_err()?;
        if !node.patterns.expand_collapse {
            return Err(not_supported());
        }
        self.actions.set_expanded(node.source, false);
        Ok(())
    }

    fn ExpandCollapseState(&self) -> windows::core::Result<ExpandCollapseState> {
        let node = self.node_or_err()?;
        if !node.patterns.expand_collapse {
            return Err(not_supported());
        }
        Ok(expand_state(node.expanded))
    }
}

impl IScrollProvider_Impl for Provider_Impl {
    fn Scroll(
        &self,
        horizontalamount: ScrollAmount,
        verticalamount: ScrollAmount,
    ) -> windows::core::Result<()> {
        let node = self.node_or_err()?;
        let Some(scroll) = node.scroll else {
            return Err(not_supported());
        };
        let horizontal = step_of(horizontalamount);
        let vertical = step_of(verticalamount);
        if horizontal != ScrollStep::None && scroll.max_x <= 0.0 {
            return Err(invalid_operation());
        }
        if vertical != ScrollStep::None && scroll.max_y <= 0.0 {
            return Err(invalid_operation());
        }
        self.actions.scroll(node.source, horizontal, vertical);
        Ok(())
    }

    fn SetScrollPercent(
        &self,
        horizontalpercent: f64,
        verticalpercent: f64,
    ) -> windows::core::Result<()> {
        let node = self.node_or_err()?;
        let Some(scroll) = node.scroll else {
            return Err(not_supported());
        };
        if horizontalpercent >= 0.0 && scroll.max_x <= 0.0 {
            return Err(invalid_operation());
        }
        if verticalpercent >= 0.0 && scroll.max_y <= 0.0 {
            return Err(invalid_operation());
        }
        self.actions
            .set_scroll_percent(node.source, horizontalpercent, verticalpercent);
        Ok(())
    }

    fn HorizontalScrollPercent(&self) -> windows::core::Result<f64> {
        let node = self.node_or_err()?;
        let scroll = node.scroll.ok_or_else(not_supported)?;
        Ok(percent(scroll.offset_x, scroll.max_x))
    }

    fn VerticalScrollPercent(&self) -> windows::core::Result<f64> {
        let node = self.node_or_err()?;
        let scroll = node.scroll.ok_or_else(not_supported)?;
        Ok(percent(scroll.offset_y, scroll.max_y))
    }

    fn HorizontalViewSize(&self) -> windows::core::Result<f64> {
        let node = self.node_or_err()?;
        let scroll = node.scroll.ok_or_else(not_supported)?;
        Ok(view_size(scroll.view_width, scroll.max_x))
    }

    fn VerticalViewSize(&self) -> windows::core::Result<f64> {
        let node = self.node_or_err()?;
        let scroll = node.scroll.ok_or_else(not_supported)?;
        Ok(view_size(scroll.view_height, scroll.max_y))
    }

    fn HorizontallyScrollable(&self) -> windows::core::Result<BOOL> {
        let node = self.node_or_err()?;
        Ok(BOOL::from(
            node.scroll.is_some_and(|scroll| scroll.max_x > 0.0),
        ))
    }

    fn VerticallyScrollable(&self) -> windows::core::Result<BOOL> {
        let node = self.node_or_err()?;
        Ok(BOOL::from(
            node.scroll.is_some_and(|scroll| scroll.max_y > 0.0),
        ))
    }
}

impl ISelectionItemProvider_Impl for Provider_Impl {
    fn Select(&self) -> windows::core::Result<()> {
        let node = self.node_or_err()?;
        if !node.patterns.selection_item {
            return Err(not_supported());
        }
        self.actions.select(node.source);
        Ok(())
    }

    fn AddToSelection(&self) -> windows::core::Result<()> {
        let node = self.node_or_err()?;
        if !node.patterns.selection_item {
            return Err(not_supported());
        }
        self.actions.add_to_selection(node.source);
        Ok(())
    }

    fn RemoveFromSelection(&self) -> windows::core::Result<()> {
        let node = self.node_or_err()?;
        if !node.patterns.selection_item {
            return Err(not_supported());
        }
        self.actions.remove_from_selection(node.source);
        Ok(())
    }

    fn IsSelected(&self) -> windows::core::Result<BOOL> {
        let node = self.node_or_err()?;
        Ok(BOOL::from(node.selected))
    }

    fn SelectionContainer(&self) -> windows::core::Result<IRawElementProviderSimple> {
        let node = self.node_or_err()?;
        Ok(match node.parent {
            Some(parent) => self.object(parent, false).into(),
            None => null_simple(),
        })
    }
}

/// 构造指向根节点的 provider。
pub fn root_provider(
    snapshot: Arc<A11yTree>,
    actions: Arc<dyn A11yActions>,
    window: isize,
    origin: (f64, f64),
) -> IRawElementProviderSimple {
    let index = snapshot.root.unwrap_or(0);
    Provider {
        snapshot,
        index,
        is_root: true,
        window,
        origin,
        actions,
    }
    .into()
}

/// 构造指向指定无障碍节点的 provider（宿主上报事件时用）。
pub fn node_provider(
    snapshot: Arc<A11yTree>,
    actions: Arc<dyn A11yActions>,
    index: usize,
    window: isize,
    origin: (f64, f64),
) -> IRawElementProviderFragment {
    Provider {
        snapshot,
        index,
        is_root: false,
        window,
        origin,
        actions,
    }
    .into()
}

/// 构造指向指定源节点的 provider；源节点不在无障碍树里时返回 `None`。
pub fn source_provider(
    snapshot: Arc<A11yTree>,
    actions: Arc<dyn A11yActions>,
    source: NodeId,
    window: isize,
    origin: (f64, f64),
) -> Option<IRawElementProviderFragment> {
    let index = snapshot.index.get(source).copied().flatten()?;
    Some(node_provider(snapshot, actions, index, window, origin))
}

/// 处理 `WM_GETOBJECT`：只响应 UIA 根对象请求，其余返回 `None` 交给宿主默认处理。
pub fn handle_wm_getobject(
    hwnd: isize,
    wparam: usize,
    lparam: isize,
    root: &IRawElementProviderSimple,
) -> Option<isize> {
    if lparam as i32 != UiaRootObjectId {
        return None;
    }
    let hwnd = HWND(hwnd as *mut core::ffi::c_void);
    // SAFETY: hwnd / wparam / lparam 来自窗口过程，root 是有效的服务端 provider。
    let result = unsafe { UiaReturnRawElementProvider(hwnd, WPARAM(wparam), LPARAM(lparam), root) };
    Some(result.0)
}

/// 触发一个 UIA 事件。
pub fn raise_event(
    provider: &IRawElementProviderSimple,
    event: UIA_EVENT_ID,
) -> windows::core::Result<()> {
    // SAFETY: provider 是有效的服务端 provider。
    unsafe { UiaRaiseAutomationEvent(provider, event) }
}

/// 触发属性变更事件。
pub fn raise_property_changed(
    provider: &IRawElementProviderSimple,
    property: UIA_PROPERTY_ID,
    old: &VARIANT,
    new: &VARIANT,
) -> windows::core::Result<()> {
    // SAFETY: provider 有效，两个 VARIANT 在调用期间存活。
    unsafe { UiaRaiseAutomationPropertyChangedEvent(provider, property, old, new) }
}

/// 触发结构变更事件。
pub fn raise_structure_changed(
    provider: &IRawElementProviderSimple,
    kind: StructureChangeType,
    runtime_id: &[i32],
) -> windows::core::Result<()> {
    let mut ids = runtime_id.to_vec();
    // SAFETY: ids 在调用期间存活，长度与传入的指针一致。
    unsafe { UiaRaiseStructureChangedEvent(provider, kind, ids.as_mut_ptr(), ids.len() as i32) }
}
