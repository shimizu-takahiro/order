//! Read clipboard snapshots and publish Unicode text using the same ownership guard.
use anyhow::{ensure, Result};
use std::{ffi::OsString, io::Cursor, os::windows::ffi::OsStringExt, path::PathBuf};
use windows_sys::Win32::{
    Foundation::{GlobalFree, HWND},
    System::{DataExchange::*, Memory::*},
    UI::Shell::{DragQueryFileW, HDROP},
};

pub enum Contents {
    Files(Vec<PathBuf>),
    Image(Vec<u8>),
    Other,
}
const CF_UNICODETEXT: u32 = 13;
const MAX_TEXT_UNITS: usize = 65_536;

struct Clipboard;
impl Drop for Clipboard {
    fn drop(&mut self) {
        unsafe {
            CloseClipboard();
        }
    }
}

unsafe fn bytes(format: u32) -> Result<Vec<u8>> {
    let handle = GetClipboardData(format);
    ensure!(!handle.is_null(), "Clipboard data unavailable");
    let len = GlobalSize(handle);
    ensure!(
        len > 0 && len <= 80 * 1024 * 1024,
        "Clipboard image is too large or empty"
    );
    let ptr = GlobalLock(handle);
    ensure!(!ptr.is_null(), "Clipboard memory unavailable");
    let data = std::slice::from_raw_parts(ptr.cast::<u8>(), len).to_vec();
    GlobalUnlock(handle);
    Ok(data)
}
/// Open without an owner window: reading needs none, and the UI window must not
/// receive clipboard messages. Another process often holds the clipboard for a
/// few milliseconds right after copying, so retry briefly before reporting it busy.
fn open(owner: HWND) -> Result<Clipboard> {
    for attempt in 0..20 {
        if unsafe { OpenClipboard(owner) } != 0 {
            return Ok(Clipboard);
        }
        if attempt < 19 {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
    anyhow::bail!("Clipboard is busy. Try again.")
}

/// `owner` is the live launcher HWND. EmptyClipboard requires a real owner
/// before SetClipboardData can transfer ownership of the allocation.
pub fn write_text(owner: isize, text: &str) -> Result<()> {
    ensure!(owner != 0, "Clipboard owner is unavailable");
    ensure!(
        !text.contains('\0'),
        "Clipboard text contains a null character"
    );
    let wide = text.encode_utf16().chain([0]).collect::<Vec<_>>();
    let _guard = open(owner as HWND)?;
    unsafe {
        let handle = GlobalAlloc(GMEM_MOVEABLE, std::mem::size_of_val(wide.as_slice()));
        ensure!(!handle.is_null(), "Could not allocate clipboard text");
        let transferred = (|| -> Result<()> {
            let ptr = GlobalLock(handle).cast::<u16>();
            ensure!(!ptr.is_null(), "Clipboard memory unavailable");
            std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
            GlobalUnlock(handle);
            ensure!(EmptyClipboard() != 0, "Could not clear the clipboard");
            ensure!(
                !SetClipboardData(CF_UNICODETEXT, handle).is_null(),
                "Could not publish clipboard text"
            );
            Ok(())
        })();
        if transferred.is_err() {
            GlobalFree(handle);
        }
        transferred
    }
}

/// Snapshot the declared Unicode clipboard format without changing its owner.
pub fn read_text() -> Result<String> {
    let _guard = open(std::ptr::null_mut())?;
    unsafe {
        ensure!(
            IsClipboardFormatAvailable(CF_UNICODETEXT) != 0,
            "The clipboard does not contain Unicode text"
        );
        let handle = GetClipboardData(CF_UNICODETEXT);
        ensure!(!handle.is_null(), "Clipboard text is unavailable");
        let units = GlobalSize(handle) / 2;
        let ptr = GlobalLock(handle).cast::<u16>();
        ensure!(!ptr.is_null(), "Clipboard text memory is unavailable");
        let result = decode_text(std::slice::from_raw_parts(
            ptr,
            units.min(MAX_TEXT_UNITS + 1),
        ));
        GlobalUnlock(handle);
        result
    }
}

fn decode_text(units: &[u16]) -> Result<String> {
    let end = units
        .iter()
        .position(|&unit| unit == 0)
        .ok_or_else(|| anyhow::anyhow!("Clipboard text is too long or has no terminator"))?;
    Ok(String::from_utf16(&units[..end])?)
}
/// `GlobalSize` may round up: drop whatever follows the PNG's IEND chunk.
fn trim_png(mut data: Vec<u8>) -> Vec<u8> {
    let mut at = 8;
    while at + 12 <= data.len() {
        let len = u32::from_be_bytes(data[at..at + 4].try_into().unwrap()) as usize;
        let end = at.saturating_add(12).saturating_add(len);
        if &data[at + 4..at + 8] == b"IEND" {
            if end <= data.len() {
                data.truncate(end);
            }
            break;
        }
        at = end;
    }
    data
}
unsafe fn file_list(drop: HDROP) -> Result<Vec<PathBuf>> {
    ensure!(!drop.is_null(), "Clipboard file list unavailable");
    let mut files = vec![];
    for i in 0..DragQueryFileW(drop, u32::MAX, std::ptr::null_mut(), 0) {
        let len = DragQueryFileW(drop, i, std::ptr::null_mut(), 0);
        let mut name = vec![0; len as usize + 1];
        let read = DragQueryFileW(drop, i, name.as_mut_ptr(), len + 1);
        ensure!(read > 0, "Cannot read clipboard path");
        files.push(PathBuf::from(OsString::from_wide(&name[..read as usize])));
    }
    Ok(files)
}
pub fn image_bytes(data: Vec<u8>, png: bool) -> Result<Vec<u8>> {
    use image::{DynamicImage, ImageDecoder, ImageFormat};
    let reader = Cursor::new(&data);
    let decoder: Box<dyn ImageDecoder> = if png {
        Box::new(image::codecs::png::PngDecoder::new(reader)?)
    } else {
        Box::new(image::codecs::bmp::BmpDecoder::new_without_file_header(
            reader,
        )?)
    };
    ensure!(
        decoder.total_bytes() <= 80 * 1024 * 1024,
        "Decoded clipboard image is too large"
    );
    let image = DynamicImage::from_decoder(decoder)?;
    if png {
        return Ok(data);
    }
    let mut result = Cursor::new(vec![]);
    image.write_to(&mut result, ImageFormat::Png)?;
    Ok(result.into_inner())
}
pub fn read() -> Result<Contents> {
    let (sequence, mut formats, first) = unsafe {
        let _guard = open(std::ptr::null_mut())?;
        if IsClipboardFormatAvailable(15) != 0 {
            let files = file_list(GetClipboardData(15) as HDROP)?;
            if !files.is_empty() {
                return Ok(Contents::Files(files));
            }
        }
        let mut formats = [
            (RegisterClipboardFormatW(windows_sys::w!("PNG")), true),
            (RegisterClipboardFormatW(windows_sys::w!("image/png")), true),
            (17, false),
            (8, false),
        ]
        .into_iter()
        .filter(|(id, _)| *id != 0 && IsClipboardFormatAvailable(*id) != 0)
        .collect::<Vec<_>>()
        .into_iter();
        // Copy the preferred format while the clipboard is open; reopen only
        // when it fails to decode and another format must be tried.
        let first = formats.next().map(|(id, png)| (bytes(id), png));
        (GetClipboardSequenceNumber(), formats, first)
    };
    let Some(first) = first else {
        return Ok(Contents::Other);
    };
    let mut last = None;
    let mut next = Some(first);
    while let Some((data, png)) = next.take() {
        let data = data.map(|d| if png { trim_png(d) } else { d });
        match data.and_then(|data| image_bytes(data, png)) {
            Ok(image) => return Ok(Contents::Image(image)),
            Err(e) => last = Some(e),
        }
        if let Some((id, png)) = formats.next() {
            next = Some((
                unsafe {
                    let _guard = open(std::ptr::null_mut())?;
                    ensure!(
                        GetClipboardSequenceNumber() == sequence,
                        "Clipboard changed; paste again"
                    );
                    bytes(id)
                },
                png,
            ));
        }
    }
    if let Some(e) = last {
        return Err(e);
    }
    Ok(Contents::Other)
}
#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Foundation::GlobalFree;
    #[test]
    fn unicode_text_ends_at_its_terminator() {
        let wide = "Selected 日本語 🐈"
            .encode_utf16()
            .chain([0, 9])
            .collect::<Vec<_>>();
        assert_eq!(decode_text(&wide).unwrap(), "Selected 日本語 🐈");
        assert!(decode_text(&[0xff]).is_err());
        assert!(decode_text(&[0xd800, 0]).is_err());
    }
    #[test]
    fn dib_and_png_preserve_pixels() {
        let mut dib = vec![0; 44];
        dib[0] = 40;
        dib[4] = 1;
        dib[8] = 1;
        dib[12] = 1;
        dib[14] = 24;
        dib[40..44].copy_from_slice(&[3, 2, 1, 0]);
        let png = image_bytes(dib, false).unwrap();
        let round = image_bytes(png, true).unwrap();
        assert_eq!(
            image::load_from_memory(&round).unwrap().to_rgb8().as_raw(),
            &[1, 2, 3]
        );
    }
    #[test]
    fn png_slack_after_iend_is_dropped() {
        let mut png = vec![];
        image::DynamicImage::new_rgb8(2, 2)
            .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let mut padded = png.clone();
        padded.extend([0xAB; 13]);
        assert_eq!(trim_png(padded), png);
        assert_eq!(trim_png(png.clone()), png);
    }
    #[test]
    fn hdrop_preserves_both_unicode_paths() {
        let mut data = vec![0u8; 20];
        data[0] = 20;
        data[16] = 1;
        for name in [r"C:\Documents\one.txt", r"C:\Documents\日本語.txt"] {
            for c in name.encode_utf16().chain([0]) {
                data.extend(c.to_le_bytes());
            }
        }
        data.extend([0, 0]);
        unsafe {
            let h = GlobalAlloc(GMEM_MOVEABLE, data.len());
            assert!(!h.is_null());
            let ptr = GlobalLock(h);
            assert!(!ptr.is_null());
            std::ptr::copy_nonoverlapping(data.as_ptr(), ptr.cast(), data.len());
            GlobalUnlock(h);
            let files = file_list(h).unwrap();
            GlobalFree(h);
            assert_eq!(
                files,
                [
                    PathBuf::from(r"C:\Documents\one.txt"),
                    PathBuf::from(r"C:\Documents\日本語.txt")
                ]
            );
        }
    }
}
