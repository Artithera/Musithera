use eframe::egui::ColorImage;

type Rgb = [f32; 3];
fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t.clamp(0., 1.))
}
fn grain(x: u32, y: u32) -> f32 {
    let mut n = x.wrapping_mul(1973) ^ y.wrapping_mul(9277);
    n = (n ^ (n >> 13)).wrapping_mul(0x85ebca6b);
    (n ^ (n >> 16)) as f32 / u32::MAX as f32
}

// The artwork is a fixed set of local textures. Painting a frame only draws quads.
fn silk(x: f32, y: f32) -> Rgb {
    let deep = [14., 16., 23.];
    let side = (2. * x - 1.).abs();
    let mut rgb = mix(deep, [38., 37., 66.], 0.33 + side * 0.32);
    for i in 0..3 {
        let a = i as f32;
        let center = 0.46
            + 0.14 * (x * 7. + a * 0.55).sin()
            + 0.19 * (x * 11. - 1. + a * 0.8).sin()
            + 0.10 * a;
        let width = 0.15 + 0.12 * (x * 10. + a * 0.4).cos();
        let t = (y - center) / width;
        let glow = (-t * t * 0.52).exp();
        let band = (t * 72. + 8. * (x * 7. + t).sin()).cos().abs().powi(10);
        let edge = (-(t - 0.7).abs() * 10.).exp();
        let light = (glow * (0.28 + band * 0.44) + edge * 0.43) * side.powi(2);
        let color = if x < 0.5 {
            [[23., 130., 163.], [42., 229., 198.], [114., 129., 252.]][i]
        } else {
            [[82., 85., 210.], [166., 102., 251.], [231., 146., 222.]][i]
        };
        for k in 0..3 {
            rgb[k] += light * color[k]
        }
    }
    mix(rgb, deep, ((y - 0.67) * 3.1).clamp(0., 1.))
}

fn landscape(index: usize, x: f32, y: f32) -> Rgb {
    let (sky, horizon, sun, night) = match index {
        0 => (
            [45., 40., 103.],
            [255., 147., 113.],
            [255., 231., 176.],
            [30., 22., 56.],
        ),
        1 => (
            [7., 31., 57.],
            [56., 173., 183.],
            [180., 255., 223.],
            [7., 26., 49.],
        ),
        2 => (
            [33., 10., 80.],
            [225., 47., 148.],
            [255., 171., 99.],
            [32., 9., 64.],
        ),
        _ => (
            [133., 60., 62.],
            [250., 179., 100.],
            [255., 224., 148.],
            [73., 26., 36.],
        ),
    };
    let mut rgb = mix(sky, horizon, y * 1.66);
    let cx = [0.68, 0.39, 0.55, 0.73][index];
    let d = ((x - cx).powi(2) * 2.2 + (y - 0.38).powi(2)).sqrt();
    if index == 1 {
        let v = y - 0.24 - 0.12 * (x * 6. + 0.2).sin();
        let curtain =
            (-v.abs() * 6.).exp() * (0.43 + 0.12 * (x * 84.).sin() + 0.22 * (x * 17.).sin());
        rgb = mix(rgb, [89., 255., 174.], curtain)
    } else {
        rgb = mix(rgb, sun, (-d * 5.).exp() * 0.9);
        if d < [0.147, 0., 0.229, 0.18][index]
            && !(index == 2 && y > 0.37 && (y * 145.).sin() < 0.0)
        {
            rgb = if index == 2 {
                mix(sun, [251., 52., 147.], (y - 0.24) * 3.)
            } else {
                sun
            };
        }
    }
    for l in 0..5 {
        let a = l as f32;
        let t = x * 7. + a * 2.35 + index as f32;
        let mut h = 0.48 + 0.075 * a + t.sin() * 0.07 + (t * 1.6).cos() * 0.05;
        if index != 3 {
            for (freq, amp) in [(3.3, 0.028), (8.9, 0.012), (21., 0.009), (51., 0.004)] {
                h += (t * freq).sin() * amp;
            }
        }
        if index == 2 {
            h += 0.22 - (x - 0.5).abs() * 0.6
        }
        if y > h {
            rgb = mix(horizon, night, 0.26 + 0.145 * a + 0.44 * (y - h))
        }
    }
    if index == 2 && y > 0.63 {
        let z = y - 0.60;
        let line = (0.7 / z).sin().abs() < 0.04 || ((x - 0.5) * 8. / z).sin().abs() < 0.065;
        rgb = if line {
            [162., 62., 203.]
        } else {
            mix([115., 28., 119.], night, z * 6.)
        }
    }
    mix(rgb, [9., 11., 19.], ((y - 0.48) * 1.85).max(0.))
}

pub fn images() -> Vec<ColorImage> {
    (0..5)
        .map(|i| {
            let [w, h] = if i == 0 { [1440, 440] } else { [432, 264] };
            let cache = crate::engine::home().join("Artwork").join(format!("v1-{i}.rgb"));
            if let Ok(bytes) = std::fs::read(&cache) && bytes.len() == w * h * 3 {
                return ColorImage::from_rgb([w, h], &bytes);
            }
            let mut bytes = Vec::with_capacity(w * h * 3);
            for y in 0..h {
                for x in 0..w {
                    let (u, v) = (x as f32 / w as f32, y as f32 / h as f32);
                    let mut color = if i == 0 {
                        silk(u, v)
                    } else {
                        landscape(i - 1, u, v)
                    };
                    let g = grain(x as u32, y as u32);
                    if i != 0 && v < 0.32 && g > 0.9987 {
                        color = mix(color, [255.; 3], 0.72)
                    }
                    bytes.extend(color.map(|c| (c + (g - 0.5) * 7.) as u8))
                }
            }
            if let Some(parent) = cache.parent() && std::fs::create_dir_all(parent).is_ok() {
                use std::io::Write;
                if let Ok(mut tmp) = tempfile::NamedTempFile::new_in(parent) && tmp.write_all(&bytes).is_ok() {
                    let _ = tmp.persist(&cache);
                }
            }
            ColorImage::from_rgb([w, h], &bytes)
        })
        .collect()
}
