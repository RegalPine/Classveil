//! The workbench's menu bar vocabulary (JRX-TECH-013 §6.1).
//!
//! Like [`crate::commands`], this module is *pure data*: which titles exist, what
//! each row is called and what pressing it runs are decided here so headless CI
//! can gate the menu bar (§11.1). `app` only projects [`entries`] into elements.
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
            Entry::keyed("复制路径", Action::CopyPath).grouped(),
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
}
