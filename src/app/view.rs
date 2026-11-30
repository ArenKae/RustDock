use slint::{Color, Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel};

use crate::DockItemView;
use crate::model::dock_item::DockItem;
use crate::platform::windows::icons::{self, IconBitmap};
use crate::services::icon_cache::IconLoad;

const TINTS: [u32; 8] = [
    0xe57373, 0xffb74d, 0xfbc02d, 0x81c784, 0x4dd0e1, 0x64b5f6, 0x9575cd, 0xf06292,
];

pub struct ItemIcon {
    pub image: Option<Image>,
    pub target_missing: bool,
}

pub fn dock_items(items: &[DockItem], icons: &[ItemIcon]) -> ModelRc<DockItemView> {
    ModelRc::new(VecModel::from(item_views(items, icons)))
}

pub fn item_views(items: &[DockItem], icons: &[ItemIcon]) -> Vec<DockItemView> {
    items
        .iter()
        .enumerate()
        .map(|(index, item)| {
            let icon = icons.get(index);
            DockItemView {
                id: item.id.0 as i32,
                label: item.label.as_str().into(),
                glyph: glyph(&item.label).into(),
                tint: Color::from_argb_encoded(0xff00_0000 | TINTS[index % TINTS.len()]),
                icon: icon.and_then(|icon| icon.image.clone()).unwrap_or_default(),
                has_icon: icon.is_some_and(|icon| icon.image.is_some()),
                target_missing: icon.is_some_and(|icon| icon.target_missing),
                separator: item.is_separator(),
            }
        })
        .collect()
}

pub fn load_icon(load: &IconLoad, px: u32) -> Option<Image> {
    let bitmap = match load {
        IconLoad::ShellItem(name) => icons::shell_item_icon(name, px),
        IconLoad::IconFile(path) => icons::icon_file_icon(path, px),
        IconLoad::RecycleBinStock { full } => icons::recycle_bin_stock_icon(*full, px),
        IconLoad::Placeholder => return None,
        IconLoad::ImageFile(path) => {
            return Image::load_from_path(std::path::Path::new(path)).ok();
        }
    };
    match bitmap {
        Ok(bitmap) => Some(to_image(&bitmap)),
        Err(error) => {
            tracing::debug!(?load, %error, "icon unavailable");
            None
        }
    }
}

fn to_image(bitmap: &IconBitmap) -> Image {
    let buffer = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
        &bitmap.rgba_premultiplied,
        bitmap.width,
        bitmap.height,
    );
    Image::from_rgba8_premultiplied(buffer)
}

pub fn glyph(label: &str) -> String {
    let mut initials = label
        .split_whitespace()
        .filter_map(|word| word.chars().next());
    match (initials.next(), initials.next()) {
        (Some(first), Some(second)) => first.to_uppercase().chain(second.to_uppercase()).collect(),
        (Some(first), None) => first.to_uppercase().collect(),
        _ => "?".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glyph_uses_the_first_two_initials() {
        assert_eq!(glyph("File Explorer"), "FE");
        assert_eq!(glyph("task manager extra"), "TM");
        assert_eq!(glyph("Downloads"), "D");
        assert_eq!(glyph("  élan  vital "), "ÉV");
        assert_eq!(glyph(""), "?");
        assert_eq!(glyph("   "), "?");
    }

    const TINY_PNG: [u8; 70] = [
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6,
        0, 0, 0, 31, 21, 196, 137, 0, 0, 0, 13, 73, 68, 65, 84, 120, 218, 99, 252, 207, 192, 80,
        15, 0, 4, 133, 1, 128, 132, 169, 140, 33, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];

    #[test]
    fn png_files_load_through_slint() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("icon.png");
        std::fs::write(&path, TINY_PNG).unwrap();
        let image = load_icon(
            &IconLoad::ImageFile(path.to_string_lossy().into_owned()),
            48,
        );
        assert_eq!(image.map(|image| image.size().width), Some(1));
    }

    #[test]
    fn an_unreadable_image_file_yields_no_icon() {
        assert!(
            load_icon(
                &IconLoad::ImageFile("C:\\RustDock-missing\\x.png".to_owned()),
                48
            )
            .is_none()
        );
    }
}
