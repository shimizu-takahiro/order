use anyhow::{bail, ensure, Result};
use std::{
    io::Write,
    ptr::{null, null_mut},
    slice,
};
use windows_sys::Win32::{Foundation::*, Graphics::Gdi::*};

pub struct Frame {
    pub bounds: RECT,
    pub width: i32,
    pub height: i32,
    pub pixels: Vec<u32>,
}

pub fn monitors() -> Result<Vec<RECT>> {
    unsafe extern "system" fn visit(_: HMONITOR, _: HDC, r: *mut RECT, data: LPARAM) -> i32 {
        // A panic must not unwind into Windows: stop the enumeration instead.
        std::panic::catch_unwind(|| (*(data as *mut Vec<RECT>)).push(*r)).map_or(0, |()| 1)
    }
    let mut bounds = Vec::new();
    unsafe {
        ensure!(
            EnumDisplayMonitors(
                null_mut(),
                null(),
                Some(visit),
                &mut bounds as *mut _ as isize
            ) != 0,
            "EnumDisplayMonitors failed"
        )
    }
    ensure!(!bounds.is_empty(), "no monitors");
    Ok(bounds)
}

pub fn info(w: i32, h: i32) -> BITMAPINFO {
    let mut info = BITMAPINFO::default();
    info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    info.bmiHeader.biWidth = w;
    info.bmiHeader.biHeight = -h;
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    info
}

pub fn grab(bounds: RECT) -> Result<Frame> {
    let w = bounds.right - bounds.left;
    let h = bounds.bottom - bounds.top;
    ensure!(w > 0 && h > 0, "empty monitor");
    unsafe {
        let dc = GetDC(null_mut());
        ensure!(!dc.is_null(), "screen DC unavailable");
        let mem = CreateCompatibleDC(dc);
        let mut bits = null_mut();
        let bmp = CreateDIBSection(dc, &info(w, h), DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        let old = if !mem.is_null() && !bmp.is_null() {
            SelectObject(mem, bmp)
        } else {
            null_mut()
        };
        let ok = !old.is_null()
            && BitBlt(
                mem,
                0,
                0,
                w,
                h,
                dc,
                bounds.left,
                bounds.top,
                SRCCOPY | CAPTUREBLT,
            ) != 0
            && GdiFlush() != 0;
        let pixels = if ok {
            slice::from_raw_parts(bits as *const u32, w as usize * h as usize).to_vec()
        } else {
            Vec::new()
        };
        if !old.is_null() {
            SelectObject(mem, old);
        }
        if !bmp.is_null() {
            DeleteObject(bmp);
        }
        if !mem.is_null() {
            DeleteDC(mem);
        }
        ReleaseDC(null_mut(), dc);
        ensure!(ok, "GDI capture failed");
        Ok(Frame {
            bounds,
            width: w,
            height: h,
            pixels,
        })
    }
}

/// The pixels between two corners, both included: the last row and column of
/// a display can be selected.
pub fn selection(a: POINT, b: POINT) -> RECT {
    RECT {
        left: a.x.min(b.x),
        top: a.y.min(b.y),
        right: a.x.max(b.x) + 1,
        bottom: a.y.max(b.y) + 1,
    }
}
/// The smallest rectangle covering every display, exclusive on the right and bottom.
pub fn union(bounds: impl IntoIterator<Item = RECT>) -> Option<RECT> {
    bounds.into_iter().reduce(|a, b| RECT {
        left: a.left.min(b.left),
        top: a.top.min(b.top),
        right: a.right.max(b.right),
        bottom: a.bottom.max(b.bottom),
    })
}

// Physical virtual-desktop coordinates. Gaps between non-aligned monitors stay black.
pub fn encode(frames: &[Frame], r: RECT, out: impl Write) -> Result<()> {
    let w = r.right - r.left;
    let h = r.bottom - r.top;
    ensure!(w > 0 && h > 0, "empty rectangle");
    let mut rgb = vec![0u8; w as usize * h as usize * 3];
    let mut intersects = false;
    for frame in frames {
        let f = frame.bounds;
        let left = r.left.max(f.left);
        let right = r.right.min(f.right);
        for y in r.top.max(f.top)..r.bottom.min(f.bottom) {
            if left >= right {
                continue;
            }
            intersects = true;
            let start = ((y - f.top) * frame.width + left - f.left) as usize;
            let dest = (((y - r.top) * w + left - r.left) * 3) as usize;
            for (i, p) in frame.pixels[start..start + (right - left) as usize]
                .iter()
                .enumerate()
            {
                rgb[dest + 3 * i..dest + 3 * i + 3].copy_from_slice(&[
                    (p >> 16) as u8,
                    (p >> 8) as u8,
                    *p as u8,
                ]);
            }
        }
    }
    if !intersects {
        bail!("selection outside displays");
    }
    let mut enc = png::Encoder::new(out, w as u32, h as u32);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::Fast);
    let mut writer = enc.write_header()?;
    writer.write_image_data(&rgb)?;
    writer.finish()?;
    Ok(())
}

#[test]
fn negative_origin_cross_display_crop() {
    let mk = |x, p| Frame {
        bounds: RECT {
            left: x,
            top: 0,
            right: x + 2,
            bottom: 1,
        },
        width: 2,
        height: 1,
        pixels: vec![p; 2],
    };
    let frames = [mk(-2, 0xff0000), mk(1, 0x0000ff)];
    let mut data = vec![];
    encode(
        &frames,
        selection(POINT { x: 1, y: 0 }, POINT { x: -1, y: 0 }),
        &mut data,
    )
    .unwrap();
    let mut reader = png::Decoder::new(&data[..]).read_info().unwrap();
    let mut px = vec![0; reader.output_buffer_size()];
    reader.next_frame(&mut px).unwrap();
    assert_eq!(px, [255, 0, 0, 0, 0, 0, 0, 0, 255]);
}

#[test]
fn selection_includes_both_corners_up_to_the_last_pixel() {
    let r = selection(POINT { x: 1919, y: 1079 }, POINT { x: 0, y: 0 });
    assert_eq!((r.left, r.top, r.right, r.bottom), (0, 0, 1920, 1080));
    let all = union([
        RECT {
            left: -1280,
            top: 200,
            right: 0,
            bottom: 1224,
        },
        RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        },
    ])
    .unwrap();
    assert_eq!(
        (all.left, all.top, all.right, all.bottom),
        (-1280, 0, 1920, 1224)
    );
}

#[test]
fn full_screen_png_staging_time() {
    let (w, h) = (2560, 1080);
    let r = RECT {
        left: 0,
        top: 0,
        right: w,
        bottom: h,
    };
    let mut seed = 20261209u32;
    let pixels = (0..w * h)
        .map(|_| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            seed >> 8
        })
        .collect();
    let frames = [Frame {
        bounds: r,
        width: w,
        height: h,
        pixels,
    }];
    let mut times = vec![];
    for _ in 0..7 {
        let t = std::time::Instant::now();
        let mut file = tempfile::NamedTempFile::new().unwrap();
        encode(&frames, r, &mut file).unwrap();
        times.push(t.elapsed().as_secs_f64() * 1000.);
        assert!(file.as_file().metadata().unwrap().len() > 5_000_000);
    }
    times.sort_by(f64::total_cmp);
    println!(
        "2560x1080 high-entropy PNG staging median_ms {:.2} max_ms {:.2}",
        times[3], times[6]
    );
}
