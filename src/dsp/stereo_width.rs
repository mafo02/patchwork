//! Mid/side stereo-width processing.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StereoWidth {
    width: f32,
}

impl StereoWidth {
    pub fn new(width: f32) -> Result<Self, String> {
        if !width.is_finite() || !(0.0..=2.0).contains(&width) {
            return Err("stereo width must be finite and in 0..=2".into());
        }
        Ok(Self { width })
    }

    #[inline]
    pub fn process(&self, left: f32, right: f32, control: Option<f32>) -> (f32, f32) {
        let width = control.map_or(self.width, |value| (self.width * value).clamp(0.0, 2.0));
        if width == 1.0 {
            return (left, right);
        }
        let mid = (left + right) * 0.5;
        let side = (left - right) * 0.5 * width;
        (mid + side, mid - side)
    }

    pub fn width(&self) -> f32 {
        self.width
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn width_endpoints_preserve_mid_and_adjust_side() {
        let narrowed = StereoWidth::new(0.0).unwrap().process(0.8, 0.2, None);
        assert_eq!(narrowed, (0.5, 0.5));
        assert_eq!(
            StereoWidth::new(1.0).unwrap().process(0.8, 0.2, None),
            (0.8, 0.2)
        );
        let widened = StereoWidth::new(2.0).unwrap().process(0.8, 0.2, None);
        assert!((widened.0 - 1.1).abs() < 1e-6 && (widened.1 + 0.1).abs() < 1e-6);
        assert!(((narrowed.0 + narrowed.1) * 0.5 - 0.5).abs() < 1e-6);
        assert!(StereoWidth::new(f32::NAN).is_err());
        assert!(StereoWidth::new(2.1).is_err());
    }

    #[test]
    fn modulation_is_unitless_clamped_and_mono_stays_mono() {
        let width = StereoWidth::new(1.5).unwrap();
        assert_eq!(width.process(0.25, 0.25, Some(2.0)), (0.25, 0.25));
        let (left, right) = width.process(0.8, 0.2, Some(0.5));
        assert!((left - 0.725).abs() < 1e-6 && (right - 0.275).abs() < 1e-6);
        assert!((left + right - 1.0).abs() < 1e-6);
    }
}
