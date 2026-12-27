//! The picture of a program, taken out of its file.

use std::ptr::null_mut;

use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits, HBITMAP, HDC, ReleaseDC,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO, PrivateExtractIconsW};

/// `size` x `size` points of red, green, blue and how solid they are. `None` when the file has no icon.
pub fn read(file: &str, size: u16) -> Option<Vec<u8>> {
    // The call takes a path of up to 260 characters in a buffer of exactly that length
    let mut path = [0u16; 260];
    if file.encode_utf16().count() >= path.len() {
        return None;
    }
    path.iter_mut().zip(file.encode_utf16()).for_each(|(to, unit)| *to = unit);
    let side = i32::from(size);
    let mut icon: HICON = null_mut();
    // SAFETY: the path has its zero and its full length, there is room for the one icon that is asked for
    let n = unsafe { PrivateExtractIconsW(path.as_ptr(), 0, side, side, &mut icon, null_mut(), 1, 0) };
    if n == 0 || n == u32::MAX || icon.is_null() {
        return None;
    }
    let mut info = ICONINFO::default();
    // SAFETY: the icon is alive until the end of the function. Its two bitmaps are ours to delete, and so is the icon
    unsafe {
        let known = GetIconInfo(icon, &mut info) != 0;
        let points = known.then(|| points(&info, side)).flatten();
        for bitmap in [info.hbmColor, info.hbmMask] {
            if !bitmap.is_null() {
                DeleteObject(bitmap);
            }
        }
        DestroyIcon(icon);
        points
    }
}

fn points(info: &ICONINFO, side: i32) -> Option<Vec<u8>> {
    if info.hbmColor.is_null() {
        return None; // black and white, from the time before Windows 95
    }
    // SAFETY: the screen's own context is taken and given back here
    let dc = unsafe { GetDC(null_mut()) };
    let colour = bits(dc, info.hbmColor, side);
    let mask = bits(dc, info.hbmMask, side);
    // SAFETY: as above
    unsafe { ReleaseDC(null_mut(), dc) };
    let mut out = colour?;
    // Windows keeps blue first
    out.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p.swap(0, 2));
    if out.as_chunks::<4>().0.iter().all(|p| p[3] == 0) {
        // An old icon says with a mask what is solid
        let mask = mask?;
        for (p, m) in out.as_chunks_mut::<4>().0.iter_mut().zip(mask.as_chunks::<4>().0) {
            p[3] = if m[0] == 0 { 255 } else { 0 };
        }
    }
    Some(out)
}

fn bits(dc: HDC, bitmap: HBITMAP, side: i32) -> Option<Vec<u8>> {
    let mut out = vec![0u8; (side * side * 4) as usize];
    let header = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: side,
        biHeight: -side, // from the top down
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB,
        ..Default::default()
    };
    let mut about = BITMAPINFO { bmiHeader: header, ..Default::default() };
    // SAFETY: the buffer has room for `side` lines of `side` points of four bytes, which is what the header asks for
    let lines = unsafe { GetDIBits(dc, bitmap, 0, side as u32, out.as_mut_ptr().cast(), &mut about, DIB_RGB_COLORS) };
    (lines == side).then_some(out)
}
