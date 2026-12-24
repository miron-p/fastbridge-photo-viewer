//! Ellipse geometry in the uncropped sensor frame. Angle is measured in
//! physical image coordinates, clockwise from the positive x axis.

/// Construct FastBridge's center and axis endpoint from physical semi-axes.
/// `height_over_width` converts normalized y coordinates to physical units.
pub(crate) fn from_axes(center: [f32; 2], radius_x: f32, radius_y: f32, angle: f32, height_over_width: f32) -> Option<([[f32; 2]; 2], u8)> {
    if !center.iter().all(|v| v.is_finite()) || !radius_x.is_finite() || !radius_y.is_finite() || !angle.is_finite() || !height_over_width.is_finite() || radius_x <= 0. || radius_y <= 0. || height_over_width <= 0. { return None; }
    let axis = 100. * radius_y / radius_x;
    if !(5. ..=200.).contains(&axis) { return None; }
    let (sin, cos) = angle.sin_cos();
    let endpoint = [center[0] + radius_x * cos, center[1] + radius_x * sin / height_over_width];
    if endpoint.iter().any(|v| !(-8. ..=9.).contains(v)) { return None; }
    Some(([center, endpoint], axis.round() as u8))
}

/// Inverse of `from_axes`; preserves axis direction up to floating point error.
pub(crate) fn to_axes(points: [[f32; 2]; 2], axis: u8, height_over_width: f32) -> Option<([f32; 2], f32, f32, f32)> {
    if points.iter().flatten().any(|v| !v.is_finite()) || !(5..=200).contains(&axis) || !height_over_width.is_finite() || height_over_width <= 0. { return None; }
    let dx = points[1][0] - points[0][0];
    let dy = (points[1][1] - points[0][1]) * height_over_width;
    let radius_x = dx.hypot(dy);
    if radius_x < 0.001 { return None; }
    Some((points[0], radius_x, radius_x * axis as f32 / 100., dy.atan2(dx)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rotated_axes_round_trip_in_landscape_and_portrait_frames() {
        for aspect in [0.5, 1., 1.5] {
            for angle in [-2.4_f32, -0.5, 0., 0.5, 1.5, 3.] {
                let (points, axis) = from_axes([0.4, 0.6], 0.2, 0.1, angle, aspect).unwrap();
                let (center, x, y, a) = to_axes(points, axis, aspect).unwrap();
                assert_eq!(center, [0.4, 0.6]);
                assert!((x - 0.2).abs() < 1e-6 && (y - 0.1).abs() < 1e-6);
                assert!((a - angle).abs() < 1e-6);
            }
        }
        assert!(from_axes([0.5, 0.5], 0.2, 0.1, 0., 0.).is_none());
        assert!(to_axes([[0.5, 0.5]; 2], 100, 1.).is_none());
    }
}
