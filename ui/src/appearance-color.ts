export type Rgb = readonly [number, number, number];

export function contrast(first: Rgb, second: Rgb): number {
  const luminance = (color: Rgb) => {
    const [red, green, blue] = color.map((channel) => {
      const value = channel / 255;
      return value <= .04045 ? value / 12.92 : ((value + .055) / 1.055) ** 2.4;
    });
    return .2126 * red + .7152 * green + .0722 * blue;
  };
  const a = luminance(first) + .05;
  const b = luminance(second) + .05;
  return Math.max(a, b) / Math.min(a, b);
}

export function blend(from: Rgb, over: Rgb, opacity: number): Rgb {
  return [
    from[0] * opacity + over[0] * (1 - opacity),
    from[1] * opacity + over[1] * (1 - opacity),
    from[2] * opacity + over[2] * (1 - opacity),
  ];
}

export function parseHexColor(hex: string): Rgb {
  return [parseInt(hex.slice(1, 3), 16), parseInt(hex.slice(3, 5), 16), parseInt(hex.slice(5, 7), 16)];
}

export function shadeForContrast(source: Rgb, background: Rgb, anchor: Rgb): Rgb {
  if (contrast(source, background) >= 4.6) return source;
  // Preserve the source color wherever it is readable, with a margin for rounding.
  let low = 0, high = 1;
  for (let step = 0; step < 10; step++) {
    const candidate = (high + low) / 2;
    if (contrast(blend(anchor, source, candidate), background) < 4.6) low = candidate;
    else high = candidate;
  }
  return blend(anchor, source, high);
}

export function primaryAccent(source: Rgb, dark: Rgb, light: Rgb) {
  const useDarkLabel = contrast(source, dark) > contrast(source, light);
  const label = useDarkLabel ? dark : light;
  const hoverTint = useDarkLabel ? light : dark;
  return { fill: shadeForContrast(source, label, hoverTint), label, hoverTint };
}
