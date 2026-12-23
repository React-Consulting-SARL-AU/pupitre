pub mod tokens {
    include!(concat!(env!("OUT_DIR"), "/tokens.rs"));
}

mod action_bar;
mod agent;
mod assets;
mod button;
mod callout;
mod chart;
mod check_box;
mod clipped;
mod combobox;
mod copy;
mod details;
mod dialog;
mod fact;
mod field;
mod focus;
mod folding;
mod glide;
mod icon;
mod icon_button;
mod journal_pane;
mod kbd;
mod label;
mod listbox;
mod live_region;
mod logo;
mod markdown;
mod menu;
#[cfg(test)]
mod narrow_tests;
mod notices;
mod number_field;
mod page;
mod palette;
mod panel;
#[cfg(test)]
mod placement_tests;
mod popover;
mod progress;
mod radio_group;
mod reorder;
#[cfg(test)]
mod row_width_tests;
pub mod scale;
#[cfg(test)]
mod scale_lint_tests;
mod scroll;
mod section;
mod select;
pub mod service_logo;
mod skeleton;
mod spinner;
mod state_pill;
mod status_dot;
mod steps;
mod switch;
mod table;
mod tabs;
#[cfg(test)]
mod testing;
mod text_field;
mod theme;
mod toast;
mod tooltip;
mod typography;
mod virtual_list;
#[cfg(test)]
mod wheel_tests;
#[cfg(test)]
mod wrapping_tests;

pub use action_bar::{ActionBar, STEP_COLUMN};
pub use agent::{AgentDot, AgentIcon, AgentKind, AgentState};
pub use assets::Assets;
pub use button::{Button, ButtonSize, ButtonVariant, Flush};
pub use callout::{Callout, CalloutTone};
pub use chart::{Chart, ChartPoint, ChartTick};
pub use check_box::{CheckBox, CheckLine};
pub use clipped::Clipped;
pub use combobox::Combobox;
pub use copy::{CopyButton, CopyField, CountPill};
pub use details::Details;
pub use dialog::{ConfirmButton, ConfirmDialog, Dialog, DialogWidth};
pub use fact::{Fact, FactList};
pub use field::{Field, RequiredLegend, beside_field};
pub use focus::Look;
pub use folding::{FoldingRow, FoldingSection};
pub use icon::{Icon, IconName};
pub use icon_button::IconButton;
pub use journal_pane::{JournalContent, JournalMarkKind, JournalPane, JournalPiece, JournalRow};
pub use kbd::Kbd;
pub use label::Label;
pub use live_region::LiveRegion;
pub use logo::Logo;
pub use markdown::Markdown;
pub use menu::{ContextMenu, Menu, MenuItem, MenuTrigger};
pub use notices::{ErrorNotice, LiveDuration, PhaseState, StepFailure, WaitingNotice};
pub use number_field::NumberField;
pub use page::{EmptyState, GateScreen, Link, PAGE_ACTIONS, PAGE_HEADING, PageHeader, TileButton};
pub use palette::{Command, CommandPalette};
pub use panel::{Inset, ListRow, Panel};
pub use popover::{Hint, Popover};
pub use progress::Progress;
pub use radio_group::{RadioGroup, RadioOption};
pub use reorder::{
    Dragged, Place, REORDER_CHIP, REORDER_LINE, Reorderable, Welcome, dragging,
    scroll_while_dragging, step_chord,
};
pub use scroll::{ScrollArea, scrollbar};
pub use section::Section;
pub use select::Select;
pub use service_logo::ServiceLogo;
pub use skeleton::{Skeleton, SkeletonCards, SkeletonLines, SkeletonRows};
pub use spinner::{Spinner, WaitingLine};
pub use state_pill::StatePill;
pub use status_dot::{StatusDot, StatusShape, Tone};
pub use steps::Steps;
pub use switch::{Switch, SwitchLine};
pub use table::{Column, Direction, Sort, Table, Width};
pub use tabs::{
    TAB_ARROW_BACK, TAB_ARROW_ON, TAB_FADE_LEFT, TAB_FADE_RIGHT, TAB_STRIP, Tab, TabBar, TabbedPane,
};
pub use text_field::{FieldText, TextField};
pub use theme::{ActiveTheme, Appearance, Theme};
pub use toast::{Toast, toast_layer};
pub use tooltip::{
    TooltipLayer, tooltip_layer, with_pointer_tooltip, with_tooltip, with_tooltip_focus,
};
pub use typography::TypeExt;
pub use virtual_list::VirtualList;

use gpui::App;

/// Once, before the first window: fonts, the behaviour layer, the tooltip timing and the theme.
pub fn init(cx: &mut App) {
    gpui_base::init(cx);
    assets::register_fonts(cx);
    tooltip::install_defaults(cx);
    reorder::install(cx);
    Theme::apply(Appearance::Light, cx);
}
