import type { ActionSettings, LinkStyle, TaskStyle, Vault, VaultKind } from './types.ts';

export interface VaultAdapterInfo {
  label: string;
  summary: string;
  dailyFolder: string;
  dailyFormat: string;
  attachmentFolder: string;
  linkStyle: LinkStyle;
  taskStyle: 'checkbox' | 'logseq';
  openLabel: string;
}

export const vaultAdapters: Readonly<Record<VaultKind, VaultAdapterInfo>> = {
  auto: {
    label: 'Auto-detect',
    summary: 'Detects Obsidian (.obsidian), Logseq (logseq/config.edn), Foam (.vscode / .foam), or treats any folder as Plain Markdown.',
    dailyFolder: '',
    dailyFormat: 'YYYY-MM-DD',
    attachmentFolder: 'assets',
    linkStyle: 'markdown',
    taskStyle: 'checkbox',
    openLabel: 'Auto (matches detected vault)',
  },
  obsidian: {
    label: 'Obsidian',
    summary: 'Reads .obsidian daily-notes, Periodic Notes, and app.json; supports Obsidian Tasks recurring items and obsidian:// links.',
    dailyFolder: '',
    dailyFormat: 'YYYY-MM-DD',
    attachmentFolder: '',
    linkStyle: 'wikilink',
    taskStyle: 'checkbox',
    openLabel: 'Obsidian (obsidian:// URI)',
  },
  logseq: {
    label: 'Logseq',
    summary: 'Reads logseq/config.edn; defaults to journals/yyyy_MM_dd.md, assets/, relative Markdown links, and - TODO / - DONE tasks.',
    dailyFolder: 'journals',
    dailyFormat: 'yyyy_MM_dd',
    attachmentFolder: 'assets',
    linkStyle: 'markdown',
    taskStyle: 'logseq',
    openLabel: 'Default Markdown app',
  },
  zettlr: {
    label: 'Zettlr',
    summary: 'Works with any local Markdown workspace; defaults to YYYY-MM-DD notes, assets/, and standard relative Markdown links.',
    dailyFolder: '',
    dailyFormat: 'YYYY-MM-DD',
    attachmentFolder: 'assets',
    linkStyle: 'markdown',
    taskStyle: 'checkbox',
    openLabel: 'Default Markdown app',
  },
  foam: {
    label: 'Foam (VS Code)',
    summary: 'Reads .vscode/settings.json (foam.openDailyNote.*) and .foam/templates/daily-note.md; opens saved notes in VS Code.',
    dailyFolder: 'journal',
    dailyFormat: 'yyyy-MM-dd',
    attachmentFolder: 'assets',
    linkStyle: 'markdown',
    taskStyle: 'checkbox',
    openLabel: 'VS Code (Code.exe)',
  },
  markdown: {
    label: 'Plain Markdown folder',
    summary: 'No vault app needed. Works on any folder (auto uses ~/Documents/Order Notes) with portable Markdown links or inline Base64 images.',
    dailyFolder: '',
    dailyFormat: 'YYYY-MM-DD',
    attachmentFolder: 'assets',
    linkStyle: 'markdown',
    taskStyle: 'checkbox',
    openLabel: 'Default Markdown app',
  },
};

export const noteTemplatePresets = [
  ['Timestamp + body', '{timestamp}\n\n{text}'],
  ['Time heading', '### {time}\n{text}'],
  ['Logseq bullet', '- {time} {text}'],
  ['Plain text', '{text}'],
] as const;

function stripLeadingRelative(raw: string): string {
  let value = raw.trim();
  while (true) {
    const next = value.replace(/^[/\\]+/, '').replace(/^\.[/\\]/, '');
    if (next === value) return value.replace(/[/\\]+$/, '');
    value = next;
  }
}

export function formatSampleDate(format: string): string {
  const sample = {
    YYYY: '2026', yyyy: '2026', GGGG: '2026',
    YY: '26', yy: '26', GG: '26',
    MM: '12', M: '12',
    DD: '13', dd: '13', D: '13',
    HH: '14', H: '14', hh: '02', h: '2', kk: '14', k: '14',
    mm: '05', m: '5', ss: '09', s: '9',
    WW: '50', W: '50', Q: '4', E: '7', d: '0',
    DDDD: '347', DDD: '347', SSS: '000', SS: '00', S: '0',
  } as Record<string, string>;
  let rest = format;
  let out = '';
  while (rest.length > 0) {
    if (rest.startsWith('[')) {
      const end = rest.indexOf(']');
      if (end < 0) return `${format} (invalid)`;
      out += rest.slice(1, end);
      rest = rest.slice(end + 1);
      continue;
    }
    const ch = rest[0];
    let count = 1;
    while (count < rest.length && rest[count] === ch) count++;
    const run = rest.slice(0, count);
    if (Object.hasOwn(sample, run)) {
      out += sample[run];
      rest = rest.slice(count);
    } else if (/[A-Za-z]/.test(ch)) {
      return `${format} (unsupported token)`;
    } else {
      out += ch;
      rest = rest.slice(1);
    }
  }
  return out || '2026-12-13';
}

function relativePath(fromDir: string, toFile: string): string {
  const fromParts = fromDir ? fromDir.split('/').filter(Boolean) : [];
  const toParts = toFile.split('/').filter(Boolean);
  let common = 0;
  while (common < fromParts.length && common < toParts.length && fromParts[common] === toParts[common]) {
    common++;
  }
  return [...Array(fromParts.length - common).fill('..'), ...toParts.slice(common)].join('/');
}

export function resolvedTaskStyle(kind: VaultKind, style: TaskStyle): 'checkbox' | 'logseq' {
  if (style === 'checkbox' || style === 'logseq') return style;
  return vaultAdapters[kind].taskStyle;
}

export function previewDailyPath(vault: Vault): string {
  const adapter = vaultAdapters[vault.kind];
  const folder = stripLeadingRelative(vault.dailyFolder ?? adapter.dailyFolder).replaceAll('\\', '/');
  const format = (vault.dailyFormat ?? adapter.dailyFormat).trim() || adapter.dailyFormat;
  const name = formatSampleDate(format).replaceAll('\\', '/');
  return folder ? `${folder}/${name}.md` : `${name}.md`;
}

export function previewVaultOutput(
  vault: Vault,
  actions: Partial<Record<string, ActionSettings>>,
): { dailyPath: string; markdown: string } {
  const adapter = vaultAdapters[vault.kind];
  const dailyPath = previewDailyPath(vault);
  const noteDir = dailyPath.includes('/') ? dailyPath.slice(0, dailyPath.lastIndexOf('/')) : '';
  const taskHeading = actions.todo?.heading?.trim() || 'Tasks';
  const noteHeading = actions.note?.heading?.trim() || 'Captured';
  const taskStyle = resolvedTaskStyle(vault.kind, vault.taskStyle);
  const defaultTaskLine = taskStyle === 'logseq' ? '- TODO {text}' : '- [ ] {text}';
  const taskLine = (actions.todo?.line?.trim() || defaultTaskLine).replace('{text}', 'Review project spec');

  const rawAssets = vault.attachmentFolder ?? adapter.attachmentFolder;
  const assetDir = rawAssets === '/'
    ? ''
    : rawAssets.startsWith('./') || rawAssets.startsWith('.\\')
      ? [noteDir, stripLeadingRelative(rawAssets)].filter(Boolean).join('/')
      : stripLeadingRelative(rawAssets).replaceAll('\\', '/');
  const linkStyle: LinkStyle = vault.linkStyle ?? adapter.linkStyle;
  const imageRel = relativePath(noteDir, assetDir ? `${assetDir}/screenshot.png` : 'screenshot.png');
  const docRel = relativePath(noteDir, assetDir ? `${assetDir}/report.pdf` : 'report.pdf');

  const imageEmbed = vault.imageEmbed === 'base64'
    ? '![screenshot.png](data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAA…)'
    : linkStyle === 'wikilink'
      ? '![[screenshot.png]]'
      : `![screenshot.png](${imageRel})`;
  const docLink = linkStyle === 'wikilink'
    ? '[[report.pdf]]'
    : `[report.pdf](${docRel})`;

  const noteBody = (vault.noteTemplate?.trim() || '{timestamp}\n\n{text}')
    .replaceAll('{timestamp}', '2026-12-13 14:05')
    .replaceAll('{date}', '2026-12-13')
    .replaceAll('{time}', '14:05')
    .replaceAll('{text}', 'Captured UI feedback from desktop test.');

  const markdown = [
    `## ${taskHeading}`,
    taskLine,
    '',
    `## ${noteHeading}`,
    noteBody,
    '',
    imageEmbed,
    docLink,
  ].join('\n');

  return { dailyPath, markdown };
}
