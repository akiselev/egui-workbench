use crate::{ActivityId, LayoutId, NavigationRequest, ObjectRef, ThemeId};
use serde::{Deserialize, Serialize};

/// Typed requests from semantic command/event handlers to the desktop shell.
///
/// Effects are data. They are queued by the runtime kernel and interpreted by a
/// UI adapter during a controlled logic phase. Application handlers therefore
/// never need stringly-typed callbacks into a particular shell implementation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorkbenchEffect {
    ToggleCommandPalette,
    ToggleQuickOpen,
    ToggleThemePicker,
    ToggleBottomPanel,
    TogglePrimarySidebar,
    ToggleSecondarySidebar,
    ToggleSettings,
    ToggleKeybindings,
    ToggleLayouts,
    SelectActivity(ActivityId),
    SelectTheme(ThemeId),
    SaveLayout(LayoutId),
    LoadLayout(LayoutId),
    Navigate(NavigationRequest),
    SetSelection(ObjectRef),
    ClearSelection,
    RequestClose,
}
