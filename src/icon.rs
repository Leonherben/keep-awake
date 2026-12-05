//! Compact procedural RGBA icon generator (zero external assets or image crates).
//!
//! Renders two crisp, anti-aliased 32x32 icons visible on both light and dark taskbars:
//! - Active: warm amber-gold sun with 8 rays
//! - Paused: cool slate crescent moon

pub const ICON_SIZE: u32 = 32;

/// Generates a 32x32 RGBA8 icon for either active (sun) or paused (crescent moon) state.
pub fn render_rgba(active: bool) -> Vec<u8> {
    let size = ICON_SIZE as usize;
    let mut buf = vec![0u8; size * size * 4];
    let center = (ICON_SIZE as f32 - 1.0) * 0.5;

    for y in 0..size {
        for x in 0..size {
            let dx = x as f32 - center;
            let dy = y as f32 - center;

            let (r, g, b, alpha) = if active {
                sample_sun(dx, dy)
            } else {
                sample_moon(dx, dy)
            };

            let off = (y * size + x) * 4;
            buf[off] = r;
            buf[off + 1] = g;
            buf[off + 2] = b;
            buf[off + 3] = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    }
    buf
}

/// Converts RGBA8 pixels to network-byte-order ARGB8 (for Linux SNI `ksni::Icon`).
#[cfg(any(target_os = "linux", test))]
pub fn render_argb(active: bool) -> Vec<u8> {
    let mut data = render_rgba(active);
    for px in data.as_chunks_mut::<4>().0 {
        px.rotate_right(1);
    }
    data
}

/// Converts RGBA8 pixels to BGRA8 (for Win32 `CreateDIBSection` / `CreateIconIndirect`).
#[cfg(any(target_os = "windows", test))]
pub fn render_bgra(active: bool) -> Vec<u8> {
    let mut data = render_rgba(active);
    for px in data.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
    }
    data
}

fn sample_sun(dx: f32, dy: f32) -> (u8, u8, u8, f32) {
    let dist = (dx * dx + dy * dy).sqrt();

    // Central warm sun disc (radius ~6.8 px)
    let core_alpha = smooth_coverage(dist - 6.8);

    // 8 rounded rays radiating from radius 9.4 to 13.6
    let mut ray_dist = f32::MAX;
    for i in 0..8 {
        let angle = (i as f32) * std::f32::consts::FRAC_PI_4;
        let (sin_a, cos_a) = angle.sin_cos();
        let proj = dx * cos_a + dy * sin_a;
        let perp = (-dx * sin_a + dy * cos_a).abs();
        let clamped = proj.clamp(9.6, 13.4);
        let d = ((proj - clamped).powi(2) + perp * perp).sqrt() - 1.35;
        if d < ray_dist {
            ray_dist = d;
        }
    }
    let ray_alpha = smooth_coverage(ray_dist);
    let alpha = core_alpha.max(ray_alpha);

    // Subtle warm gradient from golden center to rich amber rays
    let t = (dist / 14.0).clamp(0.0, 1.0);
    let r = 255u8;
    let g = (214.0 - t * 44.0) as u8;
    let b = (64.0 - t * 34.0) as u8;
    (r, g, b, alpha)
}

fn sample_moon(dx: f32, dy: f32) -> (u8, u8, u8, f32) {
    // Outer disc minus offset inner disc -> clean crescent moon
    let outer = (dx * dx + dy * dy).sqrt() - 11.2;
    let inner_dx = dx - 4.4;
    let inner_dy = dy + 3.2;
    let inner = (inner_dx * inner_dx + inner_dy * inner_dy).sqrt() - 9.2;

    // CSG subtraction: max(outer, -inner)
    let crescent_sdf = outer.max(-inner);
    let alpha = smooth_coverage(crescent_sdf);

    // Crisp cool slate-silver tone visible on dark & light backgrounds
    (156, 174, 198, alpha)
}

#[inline]
fn smooth_coverage(sdf: f32) -> f32 {
    (0.5 - sdf).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_have_expected_size_and_distinct_pixels() {
        let active = render_rgba(true);
        let paused = render_rgba(false);
        assert_eq!(active.len(), (ICON_SIZE * ICON_SIZE * 4) as usize);
        assert_eq!(paused.len(), (ICON_SIZE * ICON_SIZE * 4) as usize);
        assert_ne!(active, paused);

        let active_opaque = active.as_chunks::<4>().0.iter().filter(|p| p[3] > 200).count();
        let paused_opaque = paused.as_chunks::<4>().0.iter().filter(|p| p[3] > 200).count();
        assert!(active_opaque > 150, "sun icon should have visible pixels");
        assert!(paused_opaque > 100, "moon icon should have visible pixels");

        let argb = render_argb(true);
        let bgra = render_bgra(true);
        assert_eq!(argb.len(), active.len());
        assert_eq!(bgra.len(), active.len());
    }
}
