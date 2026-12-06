//! Formas con bordes suaves dibujadas a mano sobre un buffer de píxeles (sin librerías gráficas).

use std::f32::consts::{PI, TAU};

pub type Rgb = (u8, u8, u8);

pub struct Buf<'a> {
    pub px: &'a mut [u32],
    pub w: i32,
    pub h: i32,
}

fn clamp01(v: f32) -> f32 {
    v.max(0.0).min(1.0)
}

pub fn norm(a: f32) -> f32 {
    let a = a % TAU;
    if a < 0.0 { a + TAU } else { a }
}

/// Ángulo del punto (dx, dy) medido desde arriba en sentido horario, 0..TAU.
pub fn angle_of(dx: f32, dy: f32) -> f32 {
    norm(dy.atan2(dx) + PI / 2.0)
}

/// Porción bajo el punto (dx, dy) relativo al centro. La porción 0 está centrada arriba.
pub fn slice_at(n: usize, dx: f32, dy: f32, r_in: f32, r_out: f32) -> Option<usize> {
    if n == 0 {
        return None;
    }
    let r = (dx * dx + dy * dy).sqrt();
    if r < r_in || r > r_out {
        return None;
    }
    let step = TAU / n as f32;
    Some((((angle_of(dx, dy) + step / 2.0) / step) as usize) % n)
}

pub fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    (m(a.0, b.0), m(a.1, b.1), m(a.2, b.2))
}

impl<'a> Buf<'a> {
    pub fn clear(&mut self, c: Rgb) {
        let v = 0xFF00_0000 | (c.0 as u32) << 16 | (c.1 as u32) << 8 | c.2 as u32;
        self.px.fill(v);
    }

    #[inline]
    pub fn blend(&mut self, x: i32, y: i32, c: Rgb, a: f32) {
        if a <= 0.0 || x < 0 || y < 0 || x >= self.w || y >= self.h {
            return;
        }
        let i = (y * self.w + x) as usize;
        let d = self.px[i];
        let (dr, dg, db) = (((d >> 16) & 255) as f32, ((d >> 8) & 255) as f32, (d & 255) as f32);
        let a = a.min(1.0);
        let f = |n: u8, o: f32| (n as f32 * a + o * (1.0 - a)) as u32;
        self.px[i] = 0xFF00_0000 | f(c.0, dr) << 16 | f(c.1, dg) << 8 | f(c.2, db);
    }

    /// Rectángulo redondeado relleno.
    pub fn rrect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, c: Rgb, alpha: f32) {
        let (cx, cy, hx, hy) = (x + w / 2.0, y + h / 2.0, w / 2.0, h / 2.0);
        let r = r.min(hx).min(hy);
        for py in (y.floor() as i32 - 1)..=((y + h).ceil() as i32 + 1) {
            for px in (x.floor() as i32 - 1)..=((x + w).ceil() as i32 + 1) {
                let (qx, qy) = ((px as f32 + 0.5 - cx).abs() - (hx - r), (py as f32 + 0.5 - cy).abs() - (hy - r));
                let sdf = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - r;
                self.blend(px, py, c, clamp01(0.5 - sdf) * alpha);
            }
        }
    }

    /// Solo el borde de un rectángulo redondeado.
    pub fn rrect_border(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, bw: f32, c: Rgb, alpha: f32) {
        let (cx, cy, hx, hy) = (x + w / 2.0, y + h / 2.0, w / 2.0, h / 2.0);
        let r = r.min(hx).min(hy);
        for py in (y.floor() as i32 - 1)..=((y + h).ceil() as i32 + 1) {
            for px in (x.floor() as i32 - 1)..=((x + w).ceil() as i32 + 1) {
                let (qx, qy) = ((px as f32 + 0.5 - cx).abs() - (hx - r), (py as f32 + 0.5 - cy).abs() - (hy - r));
                let sdf = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - r;
                let band = clamp01(0.5 - sdf) * clamp01(sdf + bw + 0.5);
                self.blend(px, py, c, band * alpha);
            }
        }
    }

    pub fn circle(&mut self, cx: f32, cy: f32, r: f32, c: Rgb, alpha: f32) {
        for py in ((cy - r).floor() as i32 - 1)..=((cy + r).ceil() as i32 + 1) {
            for px in ((cx - r).floor() as i32 - 1)..=((cx + r).ceil() as i32 + 1) {
                let d = ((px as f32 + 0.5 - cx).powi(2) + (py as f32 + 0.5 - cy).powi(2)).sqrt();
                self.blend(px, py, c, clamp01(r - d + 0.5) * alpha);
            }
        }
    }

    /// Porción de anillo centrada en `center` (rad desde arriba, horario) con semiancho `half`.
    pub fn slice(&mut self, cx: f32, cy: f32, r_in: f32, r_out: f32, center: f32, half: f32, c: Rgb, alpha: f32, dashed: bool) {
        let ext = r_out.ceil() as i32 + 2;
        for py in (cy as i32 - ext)..=(cy as i32 + ext) {
            for px in (cx as i32 - ext)..=(cx as i32 + ext) {
                let (dx, dy) = (px as f32 + 0.5 - cx, py as f32 + 0.5 - cy);
                let r = (dx * dx + dy * dy).sqrt();
                if r < r_in - 1.0 || r > r_out + 1.0 {
                    continue;
                }
                let ang = angle_of(dx, dy);
                let rel = ((ang - center + PI).rem_euclid(TAU) - PI).abs();
                if rel > half + 0.05 {
                    continue;
                }
                let side = (half - rel) * r - 1.0; // px hasta el borde radial (con hueco de 2 px)
                let inside = clamp01(r_out - r + 0.5) * clamp01(r - r_in + 0.5) * clamp01(side + 0.5);
                if !dashed {
                    self.blend(px, py, c, inside * alpha);
                } else {
                    // contorno discontinuo: banda de 1,6 px pegada al borde
                    let edge = (r_out - r).min(r - r_in).min(side);
                    let band = clamp01(1.6 - edge) * clamp01(edge + 0.5);
                    let on = (((ang * r_out) / 6.0) as i32 + (r / 6.0) as i32).rem_euclid(2) == 0;
                    if on {
                        self.blend(px, py, c, band * inside.max(0.0).min(1.0).max(clamp01(edge + 1.0)) * alpha);
                    }
                }
            }
        }
    }

    /// Segmento grueso con extremos redondos (para marcas como ✓ o ×).
    pub fn line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, width: f32, c: Rgb, alpha: f32) {
        let (minx, maxx) = (x0.min(x1) - width - 1.0, x0.max(x1) + width + 1.0);
        let (miny, maxy) = (y0.min(y1) - width - 1.0, y0.max(y1) + width + 1.0);
        let (vx, vy) = (x1 - x0, y1 - y0);
        let len2 = (vx * vx + vy * vy).max(0.0001);
        for py in (miny as i32)..=(maxy as i32) {
            for px in (minx as i32)..=(maxx as i32) {
                let (qx, qy) = (px as f32 + 0.5 - x0, py as f32 + 0.5 - y0);
                let t = ((qx * vx + qy * vy) / len2).max(0.0).min(1.0);
                let d = ((qx - vx * t).powi(2) + (qy - vy * t).powi(2)).sqrt();
                self.blend(px, py, c, clamp01(width / 2.0 - d + 0.5) * alpha);
            }
        }
    }
}

/// Crea un DIB de 32 bits (arriba-abajo) y devuelve su puntero de píxeles.
pub unsafe fn dib(dc: windows::Win32::Graphics::Gdi::HDC, w: i32, h: i32) -> windows::core::Result<(windows::Win32::Graphics::Gdi::HBITMAP, *mut u32)> {
    use windows::Win32::Graphics::Gdi::*;
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
    let bmp = CreateDIBSection(dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0)?;
    Ok((bmp, bits as *mut u32))
}
