//! Tether UI: 组件层（widget、布局、视图）。
//!
//! M1+M2 阶段只做最小视图：单 Tab 单终端。
//! M3 引入：Tab 栏、侧边栏、布局引擎、基础 widget。

pub mod event;
pub mod layout;
pub mod pane;
pub mod tab_bar;
pub mod view;
pub mod widget;

pub use layout::{Align, Direction, FlexNode, LayoutResult, Padding, SizeSpec};
pub use pane::{DividerLayout, PaneId, PaneLayout, PaneNode, PaneTree, SplitDirection};

pub use tab_bar::{
    ButtonLayout, Tab, TabBar, TabBarAction, TabCloseHit, TabLayout, TAB_CLOSE_RIGHT_PAD,
    TAB_CLOSE_W,
};
pub use view::file_transfer::{
    FileTransferAction, FileTransferState, FocusPane, FsEntry, TransferDirection, TransferEntry,
    TransferUiStatus,
};
pub use view::mermaid::{render_mermaid, MermaidView};
pub use view::settings_panel::{SettingsAction, SettingsState};
pub use view::ssh_dialog::{SshAction, SshDialogState};
pub use view::TerminalView;
pub use widget::{
    Button, Dropdown, DropdownEvent, FileFilter, FilePickerAction, FilePickerState, List,
    MultiLineInput, ProgressBar, Rect, TextInput, Toggle, WidgetFrame, WidgetKey, WidgetText,
};
