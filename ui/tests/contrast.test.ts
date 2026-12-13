import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { primaryAccent, shadeForContrast, type Rgb } from '../src/appearance-color.ts';

function luminance(rgb: Rgb): number {
  const [r, g, b] = rgb.map((channel) => {
    const c = channel / 255;
    return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function contrast(foreground: Rgb, background: Rgb) {
  const [x, y] = [luminance(foreground), luminance(background)].sort((a, b) => b - a);
  return (x + 0.05) / (y + 0.05);
}

function checkContrast(foreground: Rgb, background: Rgb, label: string, minimum = 4.5) {
  const ratio = contrast(foreground, background);
  assert.ok(ratio >= minimum, `${label}: ${ratio.toFixed(2)}:1, expected ${minimum}:1`);
}

function composite(layer: Rgb, backdrop: Rgb, opacity: number): Rgb {
  return [
    backdrop[0] + (layer[0] - backdrop[0]) * opacity,
    backdrop[1] + (layer[1] - backdrop[1]) * opacity,
    backdrop[2] + (layer[2] - backdrop[2]) * opacity,
  ];
}

function declarations(rule: string): [string, string][] {
  return [...rule.matchAll(/--([\w-]+):\s*([^;]+);/g)].map(([, name, value]) => [name, value.trim()]);
}

const src = (file: string) => readFileSync(new URL(`../src/${file}`, import.meta.url), 'utf8');
const css = src('tokens.css');
const light = css.match(/:root\s*\{([^}]+)\}/)?.[1];
const dark = css.match(/@media\s*\(prefers-color-scheme:\s*dark\)\s*\{\s*:root\s*\{([^}]+)\}/)?.[1];
assert.ok(light && dark, 'Both theme palettes must be defined');
const syntax = new Set([...src('glass-chat.css').matchAll(/color:\s*var\(--(syntax-[\w-]+)\)/g)].map(([, token]) => token));
assert.ok(syntax.size >= 8, 'Expected the full syntax palette');

const black = [0, 0, 0] as const;
const white = [255, 255, 255] as const;
const nativeAccents: ReadonlyArray<readonly [string, Rgb]> = [
  ['Windows blue', [0, 120, 212]],
  ['Forest', [16, 124, 16]],
  ['Orchid', [136, 23, 152]],
  ['Orange', [247, 99, 12]],
  ['Gold', [255, 185, 0]],
  ['Red', [232, 17, 35]],
  ['Midtone gray', [121, 121, 121]],
  ['Black', black],
  ['White', white],
];
const textTokens = ['text', 'text-secondary', 'text-tertiary'];
const themes = [
  ['light', light, [247, 247, 248]],
  ['dark', dark, [25, 26, 30]],
] as const;

for (const [name, rule, acrylicTint] of themes) {
  const tokens = new Map([...declarations(light), ...declarations(rule)]);
  const color = (key: string): Rgb => {
    const hex = tokens.get(key)?.match(/#[0-9a-f]{6}/i)?.[0];
    assert.ok(hex, `${name}: missing palette token ${key}`);
    return [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16)) as unknown as Rgb;
  };
  const percentage = (key: string): number => {
    const value = tokens.get(key);
    assert.ok(value && /^\d+%$/.test(value), `${name}: missing percentage ${key}`);
    return Number(value.slice(0, -1)) / 100;
  };
  const darkLabel = color('accent-label-dark');
  const lightLabel = color('accent-label-light');
  const label = name === 'light' ? lightLabel : darkLabel;
  const hoverTint = name === 'light' ? darkLabel : lightLabel;
  const target = color(`accent-${name}-surface`);
  const anchor = name === 'light' ? darkLabel : lightLabel;
  const accents = [
    ...nativeAccents.map(([k, source]) => ({
      name: k,
      source,
      ink: shadeForContrast(source, target, anchor),
      ...primaryAccent(source, darkLabel, lightLabel),
    })),
    {
      name: 'fallback',
      source: color('accent-fallback'),
      ink: color('accent-ink'),
      fill: color('accent-fill-anchor'),
      label,
      hoverTint,
    },
  ];

  test(`${name}: solid surfaces, action identities and syntax meet WCAG AA`, () => {
    for (const surface of ['surface-solid', 'surface-elevated', 'nav-fill', 'subtle-fill', 'hover-fill']) {
      for (const fg of textTokens) checkContrast(color(fg), color(surface), `${fg} on ${surface}`);
      checkContrast(color('control-border'), color(surface), `Control border on ${surface}`, 3);
    }
    for (const surface of ['surface-solid', 'nav-fill', 'subtle-fill']) {
      checkContrast(color('text-muted-solid'), color(surface), `Muted text on ${surface}`);
    }
    for (const kind of ['create', 'complete', 'conversation', 'find', 'launch']) {
      checkContrast(color(`action-${kind}-ink`), color(`action-${kind}-fill`), `${kind} identity`);
    }
    for (const status of ['warning', 'error']) {
      checkContrast(color(status), color(`${status}-fill`), `${status} status`);
    }
    for (const key of ['text', ...syntax]) checkContrast(color(key), color('code-background'), key);
    checkContrast(color('text'), color('code-inline-background'), 'inline code text');
  });

  test(`${name}: full-range tint (0%..100%) and readable Acrylic levels meet WCAG AA`, () => {
    const tintMin = percentage('tint-min');
    const tintRange = percentage('tint-range');
    const defaultTint = Number(tokens.get('tint-level'));
    const falloff = percentage('glass-contrast-falloff');
    assert.equal(tintMin, 0, `${name}: tint slider 0% must allow full transparency`);
    assert.equal(tintRange, 1, `${name}: tint slider 100% must reach full solid fill`);
    assert.ok(defaultTint >= 0 && defaultTint <= 1, 'Default tint is within the slider range');

    const textRoles = {
      label: ['glass-label-high', 'text-secondary'],
      description: ['glass-description-high', 'text-tertiary'],
      metadata: ['glass-metadata-high', 'text-muted-solid'],
    } as const;
    const backdrops = [black, white].map((pixel) => composite(acrylicTint, pixel, 0.4));
    const sameThemeBackdrop = backdrops[name === 'dark' ? 0 : 1];
    const solid = color('surface-solid');
    const checkSurface = (surface: Rgb, weight: number, sample: string) => {
      checkContrast(color('text'), surface, `Main text on glass ${sample}`);
      for (const [role, [strong, muted]] of Object.entries(textRoles)) {
        const foreground = composite(color(strong), color(muted), weight);
        checkContrast(foreground, surface, `${role} on glass ${sample}`);
      }
      for (const accent of accents) {
        checkContrast(accent.ink, surface, `${accent.name} ink on glass ${sample}`, 3);
      }
      checkContrast(
        composite(color('glass-border-high'), color('control-border'), weight),
        surface,
        `Control border on glass ${sample}`,
        3,
      );
    };
    checkSurface(solid, 0, 'solid fallback');
    // Default translucent tint stays WCAG AA against matching desktop themes.
    checkSurface(
      composite(solid, sameThemeBackdrop, tintMin + tintRange * defaultTint),
      1 - falloff * defaultTint,
      `at default tint ${Math.round(100 * defaultTint)}%`,
    );
    // High-legibility tint range (>= 55%..100%) meets WCAG AA even over opposing pure black/white backdrops.
    for (let pct = 55; pct <= 100; pct++) {
      const level = pct / 100;
      const tint = tintMin + tintRange * level;
      for (const [index, backdrop] of backdrops.entries()) {
        const surface = composite(solid, backdrop, tint);
        checkSurface(surface, 1 - falloff * level, `at tint ${pct}% with backdrop ${index}`);
      }
    }
  });

  test(`${name}: Windows accents retain readable selection and primary roles`, () => {
    for (const { name: accent, source, ink, fill, label, hoverTint } of accents) {
      const selection = composite(source, color('selection-base'), percentage('selection-weight'));
      for (const fg of textTokens) checkContrast(color(fg), selection, `${accent}: ${fg} on selection`);
      checkContrast(ink, selection, `${accent}: selection marker`, 3);
      checkContrast(label, fill, `${accent}: primary button label`);
      checkContrast(label, composite(hoverTint, fill, percentage('accent-hover-weight')), `${accent}: hovered button label`);
      if (accent !== 'fallback' && contrast(label, source) >= 4.6) {
        assert.deepEqual(fill, source, `${accent}: a readable system color should stay unchanged`);
      }
    }
  });
}
