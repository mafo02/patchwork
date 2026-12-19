# Stereo Width

The `StereoWidth` graph module is a stateless, bounded mid/side transform. It computes:

```text
mid  = (left + right) / 2
side = (left - right) / 2
side' = side * width
left' = mid + side'
right' = mid - side'
```

Width is validated in `[0,2]`: zero folds to mono, one preserves the input exactly, and values above one scale only the side component. No normalization is applied, so widening may increase peak amplitude. Identical channels contain no side signal and remain identical at every width.

The module accepts an optional Unitless control. Its effective width is `clamp(static_width * control, 0, 2)`. The input graph must provide a Unitless signal; bipolar control is rejected. Static width is validated during graph compilation, and the optional connection is resolved by the existing typed graph compiler.

Regression tests cover endpoints, exact unity pass-through, mono, mid/side behavior, bounded control and control-unit validation. The M2.8 `stereo-width` demonstration feeds a single chorus output into three branches at widths 0, 1 and 1.75, then pans those branches left, center and right for direct comparison.
