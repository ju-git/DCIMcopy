//! Dessins de la fenêtre : barre d'étapes, illustrations, graphique, cases.

use crate::i18n::Tr;
use windows::Win32::Foundation::{COLORREF, HWND, RECT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::GdiPlus::*;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::HiDpi::OpenThemeDataForDpi;
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::core::w;

const BLUE: u32 = 0xFF25_7DE0;
const BLUE_LIGHT: u32 = 0x2425_7DE0;
const GRAY: u32 = 0xFFB4_B4B4;
const GRID: u32 = 0xFFE7_E7E7;
const WHITE: u32 = 0xFFFF_FFFF;
/// Couleurs GDI, au format 0x00BBGGRR.
const INK: COLORREF = COLORREF(0x0019_1919);
const INK_SECONDARY: COLORREF = COLORREF(0x0066_6666);

/// Démarre GDI+ pour toute la durée du programme.
pub fn init() {
    let input = GdiplusStartupInput { GdiplusVersion: 1, ..Default::default() };
    let mut token = 0;
    unsafe { GdiplusStartup(&mut token, &input, std::ptr::null_mut()) };
}

/// Image PNG décodée, conservée jusqu'à la fin du programme.
pub struct Picture(*mut GpBitmap);

impl Picture {
    pub fn load(png: &'static [u8]) -> Self {
        let mut bitmap = std::ptr::null_mut();
        unsafe {
            if let Some(stream) = SHCreateMemStream(Some(png)) {
                GdipCreateBitmapFromStream(&stream, &mut bitmap);
            }
        }
        Self(bitmap)
    }
}

/// Surface de dessin hors écran, recopiée d'un coup pour éviter le scintillement.
struct Canvas {
    target: HDC,
    dc: HDC,
    bitmap: HBITMAP,
    old: [HGDIOBJ; 2],
    rect: RECT,
    dpi: f32,
}

impl Canvas {
    fn new(target: HDC, rect: RECT, font: HFONT, dpi: u32) -> Self {
        unsafe {
            let dc = CreateCompatibleDC(Some(target));
            let bitmap = CreateCompatibleBitmap(target, rect.right, rect.bottom);
            let old = [SelectObject(dc, bitmap.into()), SelectObject(dc, font.into())];
            FillRect(dc, &rect, GetSysColorBrush(COLOR_BTNFACE));
            SetBkMode(dc, TRANSPARENT);
            Self { target, dc, bitmap, old, rect, dpi: dpi as f32 / 96.0 }
        }
    }

    fn graphics(&self, draw: impl FnOnce(&Graphics)) {
        let mut g = std::ptr::null_mut();
        unsafe {
            if GdipCreateFromHDC(self.dc, &mut g) == Ok {
                GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
                draw(&Graphics(g));
                GdipDeleteGraphics(g);
            }
        }
    }

    fn text(&self, text: &str, mut rect: RECT, color: COLORREF, format: DRAW_TEXT_FORMAT) {
        let mut wide: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            SetTextColor(self.dc, color);
            DrawTextW(self.dc, &mut wide, &mut rect, format | DT_NOPREFIX);
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            let (w, h) = (self.rect.right, self.rect.bottom);
            let _ = BitBlt(self.target, 0, 0, w, h, Some(self.dc), 0, 0, SRCCOPY);
            for object in self.old {
                SelectObject(self.dc, object);
            }
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

struct Graphics(*mut GpGraphics);

impl Graphics {
    fn brush(&self, color: u32, draw: impl FnOnce(*mut GpBrush)) {
        let mut brush = std::ptr::null_mut();
        unsafe {
            GdipCreateSolidFill(color, &mut brush);
            draw(brush.cast());
            GdipDeleteBrush(brush.cast());
        }
    }

    fn circle(&self, color: u32, x: f32, y: f32, radius: f32) {
        self.brush(color, |b| unsafe {
            GdipFillEllipse(self.0, b, x - radius, y - radius, radius * 2.0, radius * 2.0);
        });
    }

    fn rect(&self, color: u32, x: f32, y: f32, w: f32, h: f32) {
        self.brush(color, |b| unsafe {
            GdipFillRectangle(self.0, b, x, y, w, h);
        });
    }

    fn polygon(&self, color: u32, points: &[PointF]) {
        self.brush(color, |b| unsafe {
            GdipFillPolygon(self.0, b, points.as_ptr(), points.len() as i32, FillModeAlternate);
        });
    }

    fn line(&self, color: u32, width: f32, points: &[PointF]) {
        let mut pen = std::ptr::null_mut();
        unsafe {
            GdipCreatePen1(color, width, UnitPixel, &mut pen);
            GdipSetPenLineJoin(pen, LineJoinRound);
            GdipDrawLines(self.0, pen, points.as_ptr(), points.len() as i32);
            GdipDeletePen(pen);
        }
    }
}

const fn pt(x: f32, y: f32) -> PointF {
    PointF { X: x, Y: y }
}

/// Barre d'étapes ; `current` est l'étape en cours, les précédentes sont faites.
pub fn steps(dc: HDC, rect: RECT, font: HFONT, dpi: u32, labels: &[&str], current: usize) {
    let c = Canvas::new(dc, rect, font, dpi);
    let s = c.dpi;
    let cell = rect.right as f32 / labels.len() as f32;
    let (y, radius) = (16.0 * s, 13.0 * s);
    let center = |i: usize| cell * (i as f32 + 0.5);
    c.graphics(|g| {
        for i in 1..labels.len() {
            let color = if i <= current { BLUE } else { GRAY };
            g.line(color, 3.0 * s, &[pt(center(i - 1), y), pt(center(i), y)]);
        }
        for i in 0..labels.len() {
            let x = center(i);
            g.circle(if i <= current { BLUE } else { GRAY }, x, y, radius);
            if i < current {
                let check = [
                    pt(x - 5.5 * s, y + 0.5 * s),
                    pt(x - 1.5 * s, y + 4.5 * s),
                    pt(x + 6.0 * s, y - 4.0 * s),
                ];
                g.line(WHITE, 2.4 * s, &check);
            } else {
                g.circle(0xFFF0_F0F0, x, y, radius - 2.5 * s);
            }
        }
    });
    for (i, label) in labels.iter().enumerate() {
        let color = if i <= current { INK } else { INK_SECONDARY };
        if i >= current {
            let half = radius as i32;
            let (x, y) = (center(i) as i32, y as i32);
            let r = RECT { left: x - half, top: y - half, right: x + half, bottom: y + half };
            c.text(&(i + 1).to_string(), r, color, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
        }
        let left = (cell * i as f32 + 4.0 * s) as i32;
        let right = (cell * (i + 1) as f32 - 4.0 * s) as i32;
        let r = RECT { left, right, top: (34.0 * s) as i32, bottom: rect.bottom };
        c.text(label, r, color, DT_CENTER | DT_WORDBREAK);
    }
}

/// Illustration centrée, réduite si besoin en gardant ses proportions.
pub fn picture(dc: HDC, rect: RECT, font: HFONT, dpi: u32, picture: &Picture) {
    let c = Canvas::new(dc, rect, font, dpi);
    let (mut w, mut h) = (0u32, 0u32);
    unsafe {
        if picture.0.is_null() {
            return;
        }
        GdipGetImageWidth(picture.0.cast(), &mut w);
        GdipGetImageHeight(picture.0.cast(), &mut h);
        if w == 0 || h == 0 {
            return;
        }
        let scale = (rect.right as f32 / w as f32).min(rect.bottom as f32 / h as f32).min(c.dpi);
        let (dw, dh) = ((w as f32 * scale) as i32, (h as f32 * scale) as i32);
        c.graphics(|g| {
            GdipSetInterpolationMode(g.0, InterpolationModeHighQualityBicubic);
            let (x, y) = ((rect.right - dw) / 2, (rect.bottom - dh) / 2);
            GdipDrawImageRectI(g.0, picture.0.cast(), x, y, dw, dh);
        });
    }
}

/// Débits échantillonnés à intervalle régulier. L'intervalle double quand la
/// série est pleine : tout l'historique reste visible.
pub struct History {
    pub speeds: Vec<f64>,
    group: usize,
    pending: Vec<f64>,
}

impl History {
    const MAX: usize = 720;

    pub fn new() -> Self {
        Self { speeds: Vec::new(), group: 1, pending: Vec::new() }
    }

    pub fn push(&mut self, speed: f64) {
        self.pending.push(speed);
        if self.pending.len() < self.group {
            return;
        }
        self.speeds.push(self.pending.iter().sum::<f64>() / self.group as f64);
        self.pending.clear();
        if self.speeds.len() >= Self::MAX {
            self.speeds = self.speeds.chunks(2).map(|c| c.iter().sum::<f64>() / c.len() as f64).collect();
            self.group *= 2;
        }
    }
}

/// Plus petite graduation « ronde » (1, 2 ou 5 × 10ⁿ dans l'unité) au-dessus du débit.
fn axis_max(speed: f64) -> f64 {
    let mut unit = 1024.0;
    while speed / unit > 500.0 {
        unit *= 1024.0;
    }
    [1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 200.0, 500.0]
        .into_iter()
        .map(|n| n * unit)
        .find(|&n| n >= speed)
        .unwrap_or(speed)
}

/// Courbe du débit ; `elapsed` est la durée totale en secondes.
pub fn graph(dc: HDC, rect: RECT, font: HFONT, dpi: u32, tr: &Tr, history: &History, elapsed: u64) {
    let c = Canvas::new(dc, rect, font, dpi);
    let s = c.dpi;
    let max = axis_max(history.speeds.iter().copied().fold(0.0, f64::max));
    let (left, top) = (84.0 * s, 10.0 * s);
    let (right, bottom) = (rect.right as f32 - 12.0 * s, rect.bottom as f32 - 24.0 * s);
    c.graphics(|g| {
        g.rect(WHITE, 0.0, 0.0, rect.right as f32, rect.bottom as f32);
        for i in 0..=2 {
            let y = bottom - (bottom - top) * i as f32 / 2.0;
            g.line(GRID, s.max(1.0), &[pt(left, y), pt(right, y)]);
        }
        let n = history.speeds.len();
        if n >= 2 {
            let points = history.speeds.iter().enumerate().map(|(i, v)| {
                let x = left + (right - left) * i as f32 / (n - 1) as f32;
                pt(x, bottom - (bottom - top) * (v / max) as f32)
            });
            let line: Vec<PointF> = points.collect();
            let mut area = line.clone();
            area.extend([pt(right, bottom), pt(left, bottom)]);
            g.polygon(BLUE_LIGHT, &area);
            g.line(BLUE, 2.0 * s, &line);
        }
    });
    for i in 0..=2 {
        let y = (bottom - (bottom - top) * i as f32 / 2.0) as i32;
        let half = (10.0 * s) as i32;
        let r = RECT { left: 0, right: (left - 8.0 * s) as i32, top: y - half, bottom: y + half };
        let label = tr.speed(max * f64::from(i) / 2.0);
        c.text(&label, r, INK_SECONDARY, DT_RIGHT | DT_VCENTER | DT_SINGLELINE);
    }
    let r = RECT {
        left: left as i32,
        right: right as i32,
        top: (bottom + 4.0 * s) as i32,
        bottom: rect.bottom,
    };
    let time = |t: u64| {
        if t >= 3600 {
            format!("{}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60)
        } else {
            format!("{}:{:02}", t / 60, t % 60)
        }
    };
    c.text(&time(0), r, INK_SECONDARY, DT_LEFT | DT_SINGLELINE);
    c.text(&time(elapsed), r, INK_SECONDARY, DT_RIGHT | DT_SINGLELINE);
}

/// Cases à cocher de l'arbre : 1 vide, 2 cochée, 3 partielle (0 est réservé).
pub fn check_images(hwnd: HWND, dpi: u32) -> HIMAGELIST {
    unsafe {
        let size = (16 * dpi / 96) as i32;
        let list = ImageList_Create(size, size, ILC_COLOR24, 4, 0);
        let theme = OpenThemeDataForDpi(Some(hwnd), w!("BUTTON"), dpi);
        let screen = GetDC(Some(hwnd));
        let dc = CreateCompatibleDC(Some(screen));
        for state in [0, 1, 5, 9] {
            // CBS_UNCHECKEDNORMAL, CBS_CHECKEDNORMAL, CBS_MIXEDNORMAL
            let bitmap = CreateCompatibleBitmap(screen, size, size);
            let old = SelectObject(dc, bitmap.into());
            let rect = RECT { left: 0, top: 0, right: size, bottom: size };
            FillRect(dc, &rect, GetSysColorBrush(COLOR_WINDOW));
            if state != 0 {
                if theme.is_invalid() {
                    let flags = match state {
                        5 => DFCS_CHECKED,
                        9 => DFCS_BUTTON3STATE | DFCS_CHECKED,
                        _ => DFCS_BUTTONCHECK,
                    };
                    let mut r = rect;
                    let _ = DrawFrameControl(dc, &mut r, DFC_BUTTON, flags);
                } else {
                    let _ = DrawThemeBackground(theme, dc, BP_CHECKBOX.0, state, &rect, None);
                }
            }
            SelectObject(dc, old);
            ImageList_Add(list, bitmap, None);
            let _ = DeleteObject(bitmap.into());
        }
        let _ = DeleteDC(dc);
        ReleaseDC(Some(hwnd), screen);
        if !theme.is_invalid() {
            let _ = CloseThemeData(theme);
        }
        list
    }
}
