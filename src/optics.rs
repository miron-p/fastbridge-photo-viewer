//! Manual corrections in source coordinates. Keep the centre of projection
//! independent of the crop, output size and 100% inspection region.
use crate::develop::Recipe;

pub struct Lens {
    pub perspective: [f32; 4],
    pub radial: [f32; 4],
    pub fringe: [f32; 2],
}

impl Lens {
    pub fn new(r: Recipe, w: f32, h: f32) -> Self {
        Self::borrowed(&r, w, h)
    }

    pub(crate) fn borrowed(r: &Recipe, w: f32, h: f32) -> Self {
        let x = r.horizontal * 0.002;
        let y = r.vertical * 0.002;
        // Inverse mapping: positive correction samples inward at the edges
        // to stretch barrel-distorted pixels back out.
        let k = -r.distortion * 0.002;
        let red = r.ca_red * 0.00003;
        let blue = r.ca_blue * 0.00003;
        // Bound the farthest sampled colour plane inside the sensor.
        let fit = 1. / ((1. + k.max(0.)) * (1. + red.max(blue).max(0.)));
        Self {
            perspective: [x, y, 1. + x.abs() + y.abs(), 0.],
            radial: [4. / (w * w + h * h), k, fit, (r.vignette / 50.).exp2() - 1.],
            fringe: [red, blue],
        }
    }

    #[inline]
    pub fn project(&self, u: f32, v: f32, ow: f32, oh: f32) -> (f32, f32) {
        let [x, y, fit, _] = self.perspective;
        if x == 0. && y == 0. {
            return (u, v);
        }
        // The inverse homography's denominator is at least one, including
        // when both keystone corrections are at their limits.
        let d = fit + x * (u / (ow * 0.5)) + y * (v / (oh * 0.5));
        (u / d, v / d)
    }

    #[inline]
    pub fn map(&self, u: f32, v: f32) -> (f32, f32, f32) {
        let [norm, k, fit, falloff] = self.radial;
        if k == 0. && fit == 1. && falloff == 0. {
            return (u, v, 1.);
        }
        let scale = (1. + k * ((u * u + v * v) * norm)) * fit;
        let (u, v) = (u * scale, v * scale);
        let gain = 1. + falloff * ((u * u + v * v) * norm);
        (u, v, gain)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::develop::{Linear, render};
    use image::Rgb;

    #[test]
    fn perspective_and_distortion_have_the_expected_direction() {
        let lens = Lens::new(
            Recipe {
                horizontal: 100.,
                distortion: 100.,
                ..Default::default()
            },
            600.,
            400.,
        );
        let (_, left) = lens.project(-300., 200., 600., 400.);
        let (_, right) = lens.project(300., 200., 600., 400.);
        assert!(left > right && (left - 200.).abs() < 0.01);
        let (near, _, _) = lens.map(100., 0.);
        let (far, _, _) = lens.map(200., 0.);
        assert!(near < far && far < near * 2.);
    }

    #[test]
    fn extreme_corrections_never_leave_the_sensor() {
        for d in [-100., 100.] {
            for x in [-100., 0., 100.] {
                for y in [-100., 0., 100.] {
                    let lens = Lens::new(
                        Recipe {
                            horizontal: x,
                            vertical: y,
                            distortion: d,
                            ca_red: 100.,
                            ca_blue: -100.,
                            ..Default::default()
                        },
                        6000.,
                        4000.,
                    );
                    for j in -10..=10 {
                        for i in -10..=10 {
                            let (u, v) =
                                lens.project(i as f32 * 300., j as f32 * 200., 6000., 4000.);
                            let (u, v, _) = lens.map(u, v);
                            assert!(u.abs() * 1.003 <= 3000.01 && v.abs() * 1.003 <= 2000.01);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn channel_shift_and_vignette_keep_center_and_work_at_edges() {
        let src = Linear::from_fn(501, 301, |x, _| Rgb([(x * 70 + 2000) as u16; 3]));
        let base = render(&src, Recipe::default(), u32::MAX);
        let ca = render(
            &src,
            Recipe {
                ca_red: 100.,
                ca_blue: -100.,
                ..Default::default()
            },
            u32::MAX,
        );
        assert_eq!(base[(250, 150)], ca[(250, 150)]);
        let [r, g, b] = ca[(480, 150)].0;
        assert!(r > g && g > b);
        for amount in [-50., 50.] {
            let vignette = render(
                &src,
                Recipe {
                    vignette: amount,
                    ..Default::default()
                },
                u32::MAX,
            );
            assert_eq!(base[(250, 150)], vignette[(250, 150)]);
            assert_eq!(vignette[(0, 0)][0] > base[(0, 0)][0], amount > 0.);
        }
    }
}
