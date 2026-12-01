//! The workbench's menu bar vocabulary (JRX-TECH-013 §6.1).
//!
//! Like [`crate::commands`], this module is *pure data*: which titles exist, what
//! each row is called and what pressing it runs are decided here so headless CI
//! can gate the menu bar (§11.1). `app` only projects [`entries`] into elements.
//! The editor tab's right-click menu is the same kind of table — [`tab_entries`]
//! decides its rows from the strip's shape, and the same two rules apply to it.
//!
//! Two rules make the bar honest rather than decorative:
//!
//! 1. **A title appears only when it has a backed row.** VS Code's bar is
//!    文件 / 编辑 / 选择 / 视图 / 转到 / 运行 / 终端 / 帮助. 选择, 终端 and 帮助 are
//!    absent here because this workbench is a read-only source viewer: it has no
//!    multi-cursor selection to drive, no process to attach a terminal to and no
//!    help target to open. A title that opens a menu of greyed-out rows is a
//!    false affordance (§12.2), so it is not drawn at all.
//! 2. **A row that has a shortcut runs it, rather than a copy of it.** Every such
//!    row carries [`Run::Key`] with the very [`Action`] the keymap dispatches, and
//!    a test asserts the two tables cover each other. There is therefore no way
//!    for the menu to advertise ⌘W while doing something else, or for a shortcut
//!    to exist that the menu cannot show.

use crate::commands::Action;
use crate::state::{BottomTab, PickTarget};

/// One top-level menu title, in bar order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Menu {
    /// `文件` — the input, the exports and closing the editor.
    File,
    /// `编辑` — the find cycle and the path clipboard.
    Edit,
    /// `视图` — which workbench regions are showing.
    View,
    /// `转到` — moving between open editors.
    Go,
    /// `运行` — the in-flight task's own control.
    Run,
}

impl Menu {
    /// The titles in bar order, which is VS Code's order minus the titles this
    /// workbench cannot back (see the module docs).
    pub const ALL: [Menu; 5] = [Menu::File, Menu::Edit, Menu::View, Menu::Go, Menu::Run];

    /// The label drawn in the 30px bar, verbatim from the Simplified Chinese
    /// language pack.
    pub fn label(self) -> &'static str {
        match self {
            Menu::File => "文件",
            Menu::Edit => "编辑",
            Menu::View => "视图",
            Menu::Go => "转到",
            Menu::Run => "运行",
        }
    }
}

/// A region the `视图` menu can show or hide. Named rather than booled so the row
/// and the shell's toggle are the same decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Region {
    /// The explorer column (VS Code's `workbench.action.toggleSidebarVisibility`).
    Sidebar,
    /// One bottom-panel tab, which is how VS Code's own panel commands work: the
    /// command opens that tab, and pressing it again collapses the panel.
    Panel(BottomTab),
    /// VS Code's `workbench.action.toggleMaximizedPanel`.
    PanelMaximize,
}

/// The two export shapes plus the directory they need.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Export {
    /// Writes the focused class as one flat `.java` name.
    ActiveFile,
    /// Writes the whole task under `io/github/…/Foo.java` (§5.8).
    WholeTask,
    /// Chooses the directory both of them write into.
    PickDirectory,
}

/// What pressing one row does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Run {
    /// Routes through the keyboard contract, so a row and its shortcut cannot drift.
    Key(Action),
    /// Opens the native picker for one target; the answer arrives as
    /// [`crate::message::Loaded::Picked`] and is decompiled there.
    Open(PickTarget),
    /// Shows or hides a workbench region.
    Region(Region),
    /// Runs one export.
    Export(Export),
    /// Closes tabs, in [`tab_entries`]'s sense of *which* ones.
    Tab(TabCommand),
}

/// A row of an editor tab's context menu.
///
/// The command names an operation, never a tab: the shell holds the tab the
/// reader right-clicked, because a menu row is drawn long after the strip order
/// that positioned it ([`crate::state::DesktopState::close_other_tabs`] and
/// friends take the id).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabCommand {
    /// Closes the tab the menu was opened on.
    Close,
    /// Closes every other tab.
    CloseOthers,
    /// Closes the tabs to its right.
    CloseToRight,
    /// Closes all of them.
    CloseAll,
}

/// One row of one menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The label, verbatim from the language pack.
    pub label: &'static str,
    /// What the press runs.
    pub run: Run,
    /// The shortcut this row answers to, shown right-aligned. `None` is a command
    /// with no key binding, which VS Code also has (打开文件… is one).
    pub key: Option<Action>,
    /// Whether a separator is drawn above this row, i.e. whether it opens a group.
    pub group: bool,
}

impl Entry {
    fn new(label: &'static str, run: Run) -> Self {
        Self {
            label,
            run,
            key: None,
            group: false,
        }
    }

    /// A row bound to a keyboard action: the label carries no accelerator text,
    /// because [`crate::commands::shortcut_label`] renders it from `key` per
    /// platform, so the menu can never print a stale ⌘/Ctrl spelling.
    fn keyed(label: &'static str, key: Action) -> Self {
        Self {
            label,
            run: Run::Key(key),
            key: Some(key),
            group: false,
        }
    }

    fn grouped(mut self) -> Self {
        self.group = true;
        self
    }

    /// A tab-menu row bound to a batch close, which no shortcut can express —
    /// ⌘W closes the *focused* tab, while this row closes the tab under the
    /// pointer. It therefore prints no accelerator.
    fn tab(label: &'static str, command: TabCommand) -> Self {
        Self::new(label, Run::Tab(command))
    }
}

/// The rows of an editor tab's context menu, in draw order (VS Code's own set,
/// minus 固定 which this viewer has no pin state for).
///
/// `open` is how many tabs the strip holds and `index` the slot this tab sits
/// in; `focused` says whether it is the active one. Both numbers exist to keep
/// un-backable rows off the menu (§12.2): one tab cannot have an other, a last
/// tab cannot have a right, and the row that closes the focused tab is the row
/// ⌘W already runs, so it is drawn as a keyed row rather than as a copy.
#[must_use]
pub fn tab_entries(open: usize, index: usize, focused: bool) -> Vec<Entry> {
    let close = if focused {
        Entry::keyed("关闭", Action::CloseTab)
    } else {
        Entry::tab("关闭", TabCommand::Close)
    };
    let mut rows = vec![close];
    if open < 2 {
        return rows;
    }
    rows.push(Entry::tab("关闭其他", TabCommand::CloseOthers).grouped());
    if index + 1 < open {
        rows.push(Entry::tab("关闭右侧的编辑器", TabCommand::CloseToRight));
    }
    rows.push(Entry::tab("全部关闭", TabCommand::CloseAll));
    rows
}

/// The rows of one menu, in draw order.
#[must_use]
pub fn entries(menu: Menu) -> Vec<Entry> {
    match menu {
        Menu::File => vec![
            Entry::new("打开文件…", Run::Open(PickTarget::DecompileFile)),
            Entry::new("打开文件夹…", Run::Open(PickTarget::DecompileDirectory)),
            Entry::keyed("重新加载源码", Action::Refresh).grouped(),
            Entry::new("导出当前 .java", Run::Export(Export::ActiveFile)).grouped(),
            Entry::new("按包导出整个任务", Run::Export(Export::WholeTask)),
            Entry::new("选择导出目录…", Run::Export(Export::PickDirectory)),
            Entry::keyed("关闭编辑器", Action::CloseTab).grouped(),
        ],
        Menu::Edit => vec![
            Entry::keyed("在源码中查找", Action::FindFocus),
            Entry::keyed("查找下一个", Action::FindNext),
            Entry::keyed("查找上一个", Action::FindPrev),
            Entry::keyed("复制", Action::CopyPath).grouped(),
            Entry::keyed("粘贴路径", Action::PastePath),
        ],
        Menu::View => vec![
            Entry::new("切换侧边栏可见性", Run::Region(Region::Sidebar)),
            Entry::new("问题", Run::Region(Region::Panel(BottomTab::Diagnostics))).grouped(),
            Entry::new("输出", Run::Region(Region::Panel(BottomTab::Output))),
            Entry::new("恢复详情", Run::Region(Region::Panel(BottomTab::Recovery))),
            Entry::new("面板最大化", Run::Region(Region::PanelMaximize)).grouped(),
        ],
        Menu::Go => vec![
            Entry::keyed("下一个编辑器", Action::NextTab),
            Entry::keyed("上一个编辑器", Action::PrevTab),
        ],
        Menu::Run => vec![Entry::keyed("取消当前任务", Action::CancelTask)],
    }
}

/// Every row of every menu, in bar order — the handle a test uses to state that
/// no menu is drawn empty and no row is unreachable.
#[must_use]
pub fn all_entries() -> Vec<(Menu, Entry)> {
    Menu::ALL
        .into_iter()
        .flat_map(|menu| entries(menu).into_iter().map(move |entry| (menu, entry)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::bound_actions;

    /// The rows' labels, in draw order — what a reader would see.
    fn labels(rows: &[Entry]) -> Vec<&str> {
        rows.iter().map(|entry| entry.label).collect()
    }

    #[test]
    fn every_menu_has_rows() {
        for menu in Menu::ALL {
            assert!(
                !entries(menu).is_empty(),
                "{} would open an empty menu",
                menu.label()
            );
            for entry in entries(menu) {
                assert!(!entry.label.is_empty(), "a menu row cannot be blank");
            }
        }
    }

    #[test]
    fn the_menu_bar_covers_the_whole_keyboard_contract() {
        // A shortcut with no menu row is invisible to a reader who never opens the
        // bar; a menu row with no shortcut is fine. So the check runs one way only,
        // and it runs over the same table `commands` binds (§10.6, §12.2).
        let routed: Vec<Action> = all_entries()
            .into_iter()
            .filter_map(|(_, entry)| match entry.run {
                Run::Key(action) => Some(action),
                _ => None,
            })
            .collect();
        for action in bound_actions() {
            assert!(routed.contains(&action), "{action:?} has no menu row");
        }
    }

    #[test]
    fn a_keyed_row_routes_to_its_own_action() {
        // The accelerator the row prints and the action the row runs are read from
        // the one `key` field, so they cannot disagree.
        for (menu, entry) in all_entries() {
            if let Some(key) = entry.key {
                assert_eq!(
                    entry.run,
                    Run::Key(key),
                    "{:?} row of {}",
                    entry.label,
                    menu.label()
                );
            }
        }
    }

    #[test]
    fn no_two_rows_in_one_menu_share_a_label() {
        for menu in Menu::ALL {
            let rows = entries(menu);
            for (index, entry) in rows.iter().enumerate() {
                assert!(
                    !rows[..index].iter().any(|other| other.label == entry.label),
                    "{} repeats {:?}",
                    menu.label(),
                    entry.label
                );
            }
        }
    }

    #[test]
    fn the_open_commands_are_the_decompile_targets() {
        // The bar must ask for an input the single-screen flow submits, not for one
        // of the four path fields the pages no longer show (§5.3).
        let file = entries(Menu::File);
        assert_eq!(
            file.first().map(|entry| entry.run),
            Some(Run::Open(PickTarget::DecompileFile))
        );
        assert_eq!(
            file.get(1).map(|entry| entry.run),
            Some(Run::Open(PickTarget::DecompileDirectory))
        );
    }

    #[test]
    fn the_labels_are_the_language_pack() {
        let titles: Vec<&str> = Menu::ALL.iter().map(|menu| menu.label()).collect();
        assert_eq!(titles, vec!["文件", "编辑", "视图", "转到", "运行"]);
    }

    #[test]
    fn a_single_tab_menu_only_offers_close() {
        // One tab has no other, no right and no all beyond itself; drawing those
        // rows would be three ways of doing what the first row already does.
        assert_eq!(labels(&tab_entries(1, 0, true)), vec!["关闭"]);
    }

    #[test]
    fn the_middle_tab_of_three_gets_the_whole_set() {
        assert_eq!(
            labels(&tab_entries(3, 1, true)),
            vec!["关闭", "关闭其他", "关闭右侧的编辑器", "全部关闭"]
        );
    }

    #[test]
    fn a_last_tab_is_never_offered_a_right_it_does_not_have() {
        assert_eq!(
            labels(&tab_entries(3, 2, true)),
            vec!["关闭", "关闭其他", "全部关闭"]
        );
    }

    #[test]
    fn an_unfocused_tab_close_prints_no_shortcut_it_cannot_honour() {
        // ⌘W closes the *focused* tab. A 关闭 row on a tab the reader has not
        // focused runs a different command, so it cannot claim the key.
        let rows = tab_entries(2, 0, false);
        assert_eq!(rows[0].run, Run::Tab(TabCommand::Close));
        assert_eq!(rows[0].key, None);
        let rows = tab_entries(2, 0, true);
        assert_eq!(rows[0].run, Run::Key(Action::CloseTab));
        assert_eq!(rows[0].key, Some(Action::CloseTab));
    }

    #[test]
    fn every_shape_of_tab_menu_is_printable() {
        // Four positions across three sizes: labels are never blank, never twice
        // the same, and an accelerator only ever names the action the row runs.
        for (open, index, focused) in [
            (1, 0, true),
            (2, 0, false),
            (2, 1, true),
            (3, 0, true),
            (3, 2, false),
        ] {
            let rows = tab_entries(open, index, focused);
            for (at, entry) in rows.iter().enumerate() {
                assert!(!entry.label.is_empty());
                assert!(
                    !rows[..at].iter().any(|other| other.label == entry.label),
                    "a tab menu repeats {:?}",
                    entry.label
                );
                if let Some(key) = entry.key {
                    assert_eq!(entry.run, Run::Key(key));
                }
            }
        }
    }
}
