use super::dock_item::{DockItem, FolderOpenMode, ItemId, ItemTarget};

pub const RECYCLE_BIN: &str = "::{645FF040-5081-101B-9F08-00AA002F954E}";
pub const CONTROL_PANEL: &str = "::{26EE0668-A00A-44D7-9371-BEB064C98683}";
pub const THIS_PC: &str = "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresetFolder {
    Desktop,
    Documents,
    Downloads,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    TaskManager,
    ControlPanel,
    RecycleBin,
    ThisPc,
    Desktop,
    Documents,
    Downloads,
}

impl Preset {
    pub const ALL: [Preset; 7] = [
        Preset::TaskManager,
        Preset::ControlPanel,
        Preset::RecycleBin,
        Preset::ThisPc,
        Preset::Desktop,
        Preset::Documents,
        Preset::Downloads,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Preset::TaskManager => "Task Manager",
            Preset::ControlPanel => "Control Panel",
            Preset::RecycleBin => "Recycle Bin",
            Preset::ThisPc => "This PC",
            Preset::Desktop => "Desktop",
            Preset::Documents => "Documents",
            Preset::Downloads => "Downloads",
        }
    }

    pub fn item(
        self,
        id: ItemId,
        resolve: &dyn Fn(PresetFolder) -> Option<String>,
    ) -> Option<DockItem> {
        let target = match self {
            Preset::TaskManager => ItemTarget::executable("%SystemRoot%\\System32\\Taskmgr.exe"),
            Preset::ControlPanel => shell(CONTROL_PANEL),
            Preset::RecycleBin => shell(RECYCLE_BIN),
            Preset::ThisPc => shell(THIS_PC),
            Preset::Desktop => stack(resolve(PresetFolder::Desktop)?),
            Preset::Documents => stack(resolve(PresetFolder::Documents)?),
            Preset::Downloads => stack(resolve(PresetFolder::Downloads)?),
        };
        Some(DockItem::new(id, self.label(), target))
    }
}

pub fn is_recycle_bin(target: &ItemTarget) -> bool {
    matches!(target, ItemTarget::Shell { parsing_name } if parsing_name.eq_ignore_ascii_case(RECYCLE_BIN))
}

pub fn shown_when(item: &DockItem, bin_full: bool) -> DockItem {
    let mut shown = item.clone();
    if bin_full && is_recycle_bin(&item.target) {
        shown.icon = item.full_icon.clone();
    }
    shown
}

fn shell(parsing_name: &str) -> ItemTarget {
    ItemTarget::Shell {
        parsing_name: parsing_name.to_owned(),
    }
}

fn stack(path: String) -> ItemTarget {
    ItemTarget::Folder {
        path,
        open_as: FolderOpenMode::Stack,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::dock_item::IconSource;

    fn resolve(folder: PresetFolder) -> Option<String> {
        Some(format!("C:\\Users\\me\\{folder:?}"))
    }

    fn unresolved(_: PresetFolder) -> Option<String> {
        None
    }

    #[test]
    fn the_recycle_bin_is_recognized_by_its_class_id_only() {
        let bin = Preset::RecycleBin.item(ItemId(1), &resolve).unwrap();
        let panel = Preset::ControlPanel.item(ItemId(2), &resolve).unwrap();
        assert!(is_recycle_bin(&bin.target));
        assert!(!is_recycle_bin(&panel.target));
        assert!(!is_recycle_bin(&ItemTarget::executable("a.exe")));
    }

    #[test]
    fn a_full_recycle_bin_shows_its_own_icon_and_other_items_never_do() {
        let custom = |path: &str| IconSource::Custom {
            path: path.to_owned(),
        };
        let mut bin = Preset::RecycleBin.item(ItemId(1), &resolve).unwrap();
        bin.icon = custom("empty.png");
        bin.full_icon = custom("full.png");
        assert_eq!(shown_when(&bin, false).icon, custom("empty.png"));
        assert_eq!(shown_when(&bin, true).icon, custom("full.png"));
        bin.full_icon = IconSource::Auto;
        assert_eq!(shown_when(&bin, true).icon, IconSource::Auto);

        let mut panel = Preset::ControlPanel.item(ItemId(2), &resolve).unwrap();
        panel.icon = custom("panel.png");
        panel.full_icon = custom("ignored.png");
        assert_eq!(shown_when(&panel, true).icon, custom("panel.png"));
    }

    #[test]
    fn presets_carry_their_labels_and_targets() {
        let task_manager = Preset::TaskManager.item(ItemId(7), &resolve).unwrap();
        assert_eq!(task_manager.id, ItemId(7));
        assert_eq!(task_manager.label, "Task Manager");
        assert_eq!(
            task_manager.target.location(),
            "%SystemRoot%\\System32\\Taskmgr.exe"
        );
        assert_eq!(
            Preset::ThisPc.item(ItemId(1), &resolve).unwrap().target,
            shell(THIS_PC)
        );
    }

    #[test]
    fn known_folder_presets_become_stacks_of_the_resolved_path() {
        let downloads = Preset::Downloads.item(ItemId(1), &resolve).unwrap();
        assert_eq!(
            downloads.target,
            ItemTarget::Folder {
                path: "C:\\Users\\me\\Downloads".to_owned(),
                open_as: FolderOpenMode::Stack
            }
        );
        assert_eq!(Preset::Documents.item(ItemId(1), &unresolved), None);
        assert!(Preset::RecycleBin.item(ItemId(1), &unresolved).is_some());
    }

    #[test]
    fn every_preset_has_a_distinct_label() {
        let mut labels: Vec<&str> = Preset::ALL.iter().map(|preset| preset.label()).collect();
        labels.sort_unstable();
        labels.dedup();
        assert_eq!(labels.len(), Preset::ALL.len());
    }
}
