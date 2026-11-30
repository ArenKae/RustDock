use std::ffi::c_void;
use std::io;

use ::windows::Win32::Foundation::SIZE;
use ::windows::Win32::Graphics::Gdi::{
    BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, GetDIBits, GetObjectW, HBITMAP, HDC, HGDIOBJ,
};
use ::windows::Win32::System::Com::IBindCtx;
use ::windows::Win32::UI::Controls::{IImageList, ILD_TRANSPARENT};
use ::windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SHGSI_SYSICONINDEX, SHGetImageList,
    SHGetStockIconInfo, SHIL_JUMBO, SHSTOCKICONINFO, SIID_RECYCLER, SIID_RECYCLERFULL,
    SIIGBF_ICONONLY,
};
use ::windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, GetIconInfo, HICON, ICONINFO, IMAGE_ICON, LR_LOADFROMFILE, LoadImageW,
};
use ::windows::core::HSTRING;

const SOURCE_PX: u32 = 256;

pub struct IconBitmap {
    pub width: u32,
    pub height: u32,
    pub rgba_premultiplied: Vec<u8>,
}

struct Bitmap(HBITMAP);

impl Drop for Bitmap {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = DeleteObject(HGDIOBJ(self.0.0));
            }
        }
    }
}

struct MemoryDc(HDC);

impl Drop for MemoryDc {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteDC(self.0);
        }
    }
}

struct Icon(HICON);

impl Drop for Icon {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = DestroyIcon(self.0);
            }
        }
    }
}

pub fn shell_item_icon(parsing_name: &str, px: u32) -> io::Result<IconBitmap> {
    let factory: IShellItemImageFactory =
        unsafe { SHCreateItemFromParsingName(&HSTRING::from(parsing_name), None::<&IBindCtx>) }
            .map_err(io::Error::other)?;
    let size = SIZE {
        cx: SOURCE_PX as i32,
        cy: SOURCE_PX as i32,
    };
    let bitmap =
        Bitmap(unsafe { factory.GetImage(size, SIIGBF_ICONONLY) }.map_err(io::Error::other)?);
    let dc = memory_dc()?;
    let (width, height, mut pixels) = read_bgra(&dc, &bitmap)?;
    make_opaque_if_alpha_missing(&mut pixels);
    let source = finish(width, height, pixels);
    Ok(if source.width > px {
        downscale(&source, px)
    } else {
        source
    })
}

pub fn recycle_bin_stock_icon(full: bool, px: u32) -> io::Result<IconBitmap> {
    let mut info = SHSTOCKICONINFO {
        cbSize: size_of::<SHSTOCKICONINFO>() as u32,
        ..Default::default()
    };
    let id = if full {
        SIID_RECYCLERFULL
    } else {
        SIID_RECYCLER
    };
    unsafe { SHGetStockIconInfo(id, SHGSI_SYSICONINDEX, &mut info) }.map_err(io::Error::other)?;
    let list: IImageList =
        unsafe { SHGetImageList(SHIL_JUMBO as i32) }.map_err(io::Error::other)?;
    let icon = Icon(
        unsafe { list.GetIcon(info.iSysImageIndex, ILD_TRANSPARENT.0) }
            .map_err(io::Error::other)?,
    );
    let source = icon_bitmap(&icon)?;
    Ok(if source.width > px {
        downscale(&source, px)
    } else {
        source
    })
}

pub fn icon_file_icon(path: &str, px: u32) -> io::Result<IconBitmap> {
    let handle = unsafe {
        LoadImageW(
            None,
            &HSTRING::from(path),
            IMAGE_ICON,
            px as i32,
            px as i32,
            LR_LOADFROMFILE,
        )
    }
    .map_err(io::Error::other)?;
    icon_bitmap(&Icon(HICON(handle.0)))
}

fn icon_bitmap(icon: &Icon) -> io::Result<IconBitmap> {
    let mut info = ICONINFO::default();
    unsafe { GetIconInfo(icon.0, &mut info) }
        .map_err(|error| io::Error::other(format!("icon info: {error}")))?;
    let color = Bitmap(info.hbmColor);
    let mask = Bitmap(info.hbmMask);
    if color.0.is_invalid() {
        return Err(io::Error::other("monochrome icons are not supported"));
    }
    let dc = memory_dc()?;
    let (width, height, mut pixels) = read_bgra(&dc, &color)?;
    if has_no_alpha(&pixels) {
        match read_bgra(&dc, &mask) {
            Ok((mask_width, mask_height, mask_pixels))
                if mask_width == width && mask_height == height =>
            {
                apply_mask(&mut pixels, &mask_pixels);
            }
            _ => make_opaque_if_alpha_missing(&mut pixels),
        }
    }
    Ok(finish(width, height, pixels))
}

fn memory_dc() -> io::Result<MemoryDc> {
    let dc = unsafe { CreateCompatibleDC(None) };
    if dc.is_invalid() {
        return Err(io::Error::last_os_error());
    }
    Ok(MemoryDc(dc))
}

fn read_bgra(dc: &MemoryDc, bitmap: &Bitmap) -> io::Result<(u32, u32, Vec<u8>)> {
    let mut description = BITMAP::default();
    let copied = unsafe {
        GetObjectW(
            HGDIOBJ(bitmap.0.0),
            size_of::<BITMAP>() as i32,
            Some(std::ptr::from_mut(&mut description).cast::<c_void>()),
        )
    };
    if copied == 0 || description.bmWidth <= 0 || description.bmHeight <= 0 {
        return Err(io::Error::other("bitmap description unavailable"));
    }
    let (width, height) = (description.bmWidth, description.bmHeight);
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: 0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut pixels = vec![0u8; width as usize * height as usize * 4];
    let lines = unsafe {
        GetDIBits(
            dc.0,
            bitmap.0,
            0,
            height as u32,
            Some(pixels.as_mut_ptr().cast::<c_void>()),
            &mut info,
            DIB_RGB_COLORS,
        )
    };
    if lines == 0 {
        return Err(io::Error::other("bitmap pixels unavailable"));
    }
    Ok((width as u32, height as u32, pixels))
}

fn finish(width: u32, height: u32, mut pixels: Vec<u8>) -> IconBitmap {
    bgra_to_rgba(&mut pixels);
    IconBitmap {
        width,
        height,
        rgba_premultiplied: pixels,
    }
}

fn downscale(source: &IconBitmap, target_width: u32) -> IconBitmap {
    let target_height = (source.height * target_width / source.width).max(1);
    let scale_x = source.width as f32 / target_width as f32;
    let scale_y = source.height as f32 / target_height as f32;
    let mut out = Vec::with_capacity((target_width * target_height * 4) as usize);
    for y in 0..target_height {
        let (y0, y1) = (y as f32 * scale_y, (y + 1) as f32 * scale_y);
        for x in 0..target_width {
            let (x0, x1) = (x as f32 * scale_x, (x + 1) as f32 * scale_x);
            let mut sum = [0f32; 4];
            let mut total = 0f32;
            for sy in y0.floor() as u32..(y1.ceil() as u32).min(source.height) {
                let wy = (y1.min(sy as f32 + 1.0) - y0.max(sy as f32)).max(0.0);
                for sx in x0.floor() as u32..(x1.ceil() as u32).min(source.width) {
                    let weight = wy * (x1.min(sx as f32 + 1.0) - x0.max(sx as f32)).max(0.0);
                    let at = ((sy * source.width + sx) * 4) as usize;
                    for (channel, sum) in sum.iter_mut().enumerate() {
                        *sum += f32::from(source.rgba_premultiplied[at + channel]) * weight;
                    }
                    total += weight;
                }
            }
            out.extend(sum.map(|value| (value / total).round().clamp(0.0, 255.0) as u8));
        }
    }
    IconBitmap {
        width: target_width,
        height: target_height,
        rgba_premultiplied: out,
    }
}

fn bgra_to_rgba(pixels: &mut [u8]) {
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
}

fn has_no_alpha(pixels: &[u8]) -> bool {
    pixels.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 0)
}

fn make_opaque_if_alpha_missing(pixels: &mut [u8]) {
    if has_no_alpha(pixels) {
        for pixel in pixels.as_chunks_mut::<4>().0 {
            pixel[3] = 255;
        }
    }
}

fn apply_mask(pixels: &mut [u8], mask: &[u8]) {
    let masks = mask.as_chunks::<4>().0;
    for (pixel, mask_pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().zip(masks) {
        *pixel = if mask_pixel[0] == 0 {
            [pixel[0], pixel[1], pixel[2], 255]
        } else {
            [0, 0, 0, 0]
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::windows::com::Apartment;

    #[test]
    fn channels_are_swapped_from_bgra_to_rgba() {
        let mut pixels = [1, 2, 3, 4, 10, 20, 30, 40];
        bgra_to_rgba(&mut pixels);
        assert_eq!(pixels, [3, 2, 1, 4, 30, 20, 10, 40]);
    }

    fn bitmap(width: u32, height: u32, pixels: Vec<u8>) -> IconBitmap {
        IconBitmap {
            width,
            height,
            rgba_premultiplied: pixels,
        }
    }

    #[test]
    fn downscaling_averages_the_covered_pixels() {
        let source = bitmap(
            2,
            2,
            vec![0, 0, 0, 255, 100, 0, 0, 255, 0, 200, 0, 255, 0, 0, 40, 255],
        );
        let result = downscale(&source, 1);
        assert_eq!((result.width, result.height), (1, 1));
        assert_eq!(result.rgba_premultiplied, vec![25, 50, 10, 255]);
    }

    #[test]
    fn downscaling_keeps_solid_areas_and_transparency_exact() {
        let source = bitmap(4, 4, [7, 8, 9, 255].repeat(16));
        assert_eq!(
            downscale(&source, 3).rgba_premultiplied,
            [7, 8, 9, 255].repeat(9)
        );
        let clear = bitmap(4, 4, vec![0; 64]);
        assert_eq!(downscale(&clear, 2).rgba_premultiplied, vec![0; 16]);
    }

    #[test]
    fn downscaling_fractional_ratios_stays_in_bounds() {
        let source = bitmap(256, 256, [200, 100, 50, 255].repeat(256 * 256));
        let result = downscale(&source, 60);
        assert_eq!(result.rgba_premultiplied.len(), 60 * 60 * 4);
        assert!(
            result
                .rgba_premultiplied
                .chunks(4)
                .all(|pixel| pixel == [200, 100, 50, 255])
        );
    }

    #[test]
    fn images_without_any_alpha_become_opaque() {
        let mut pixels = [9, 9, 9, 0, 8, 8, 8, 0];
        make_opaque_if_alpha_missing(&mut pixels);
        assert_eq!(pixels, [9, 9, 9, 255, 8, 8, 8, 255]);
    }

    #[test]
    fn images_with_some_alpha_are_left_alone() {
        let mut pixels = [9, 9, 9, 0, 8, 8, 8, 200];
        make_opaque_if_alpha_missing(&mut pixels);
        assert_eq!(pixels, [9, 9, 9, 0, 8, 8, 8, 200]);
    }

    #[test]
    fn the_mask_decides_which_pixels_are_visible() {
        let mut pixels = [5, 6, 7, 0, 5, 6, 7, 0];
        let mask = [0, 0, 0, 0, 255, 255, 255, 0];
        apply_mask(&mut pixels, &mask);
        assert_eq!(pixels, [5, 6, 7, 255, 0, 0, 0, 0]);
    }

    fn assert_visible(icon: &IconBitmap) {
        assert!(icon.width > 0 && icon.height > 0);
        assert_eq!(
            icon.rgba_premultiplied.len(),
            (icon.width * icon.height * 4) as usize
        );
        assert!(!has_no_alpha(&icon.rgba_premultiplied));
    }

    #[test]
    #[ignore = "needs a desktop session with the Windows shell"]
    fn notepad_has_a_shell_icon() {
        let _apartment = Apartment::initialize_single_threaded().unwrap();
        let icon = shell_item_icon("C:\\Windows\\System32\\notepad.exe", 48).unwrap();
        assert_visible(&icon);
    }

    #[test]
    #[ignore = "needs a desktop session with the Windows shell"]
    fn the_recycle_bin_and_known_folders_have_shell_icons() {
        let _apartment = Apartment::initialize_single_threaded().unwrap();
        for name in [crate::model::presets::RECYCLE_BIN, "shell:Downloads"] {
            assert_visible(&shell_item_icon(name, 48).unwrap());
        }
    }

    #[test]
    #[ignore = "needs a desktop session with the Windows shell"]
    fn both_recycle_bin_states_have_stock_icons() {
        let _apartment = Apartment::initialize_single_threaded().unwrap();
        for full in [false, true] {
            assert_visible(&recycle_bin_stock_icon(full, 48).unwrap());
        }
    }

    #[test]
    #[ignore = "needs a desktop session with the Windows shell"]
    fn a_missing_path_has_no_shell_icon() {
        let _apartment = Apartment::initialize_single_threaded().unwrap();
        assert!(shell_item_icon("C:\\RustDock-missing\\nothing.exe", 48).is_err());
    }
}
