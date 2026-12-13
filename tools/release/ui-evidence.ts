import { createHash } from 'node:crypto';
import { readFileSync, writeFileSync } from 'node:fs';
import { isAbsolute, relative, resolve, sep } from 'node:path';
import type { Plugin } from 'vite';

const modulePreload = /^(?:\/)?vite\/(?:modulepreload-polyfill|preload-helper)(?:\.js)?$/;

function moduleInBundle(project: string, id: string) {
  const bareId = id.replace(/^\0/, '').split('?')[0];
  if (modulePreload.test(bareId)) {
    return { packagePath: 'node_modules/vite', module: bareId.replace(/^\//, '') };
  }
  if (!isAbsolute(bareId)) throw new Error(`Unrecognized rendered virtual module ${id}`);
  const source = relative(project, bareId).split(sep).join('/');
  if (source.startsWith('../') || isAbsolute(source)) {
    throw new Error(`Rendered module is outside the checkout: ${id}`);
  }
  if (!source.startsWith('node_modules/')) {
    if (source.startsWith('ui/')) return null;
    throw new Error(`Unrecognized rendered local module: ${id}`);
  }
  const marker = source.lastIndexOf('node_modules/');
  const segments = source.slice(marker + 'node_modules/'.length).split('/');
  const nameLength = segments[0].startsWith('@') ? 2 : 1;
  return {
    packagePath: source.slice(0, marker) + 'node_modules/' + segments.slice(0, nameLength).join('/'),
    module: segments.slice(nameLength).join('/'),
  };
}

export function releaseUiEvidence(project: string, reportPath: string): Plugin {
  return {
    name: 'order-release-ui-evidence',
    apply: 'build',
    enforce: 'post',
    writeBundle: {
      order: 'post',
      handler(output, bundle) {
        const directory = output.dir;
        if (!isAbsolute(reportPath) || !directory) {
          throw new Error('Release UI evidence requires an absolute report path and a bundle directory');
        }
        const files = Object.keys(bundle).sort().map((name) => {
          const item = bundle[name];
          const packageModules = item.type === 'chunk'
            ? Object.keys(item.modules).sort().flatMap((id) => {
              if (item.modules[id].renderedLength <= 0) return [];
              const owner = moduleInBundle(project, id);
              return owner ? [owner] : [];
            })
            : [];
          return {
            name,
            sha256: createHash('sha256').update(readFileSync(resolve(directory, name))).digest('hex'),
            packageModules,
          };
        });
        writeFileSync(reportPath, JSON.stringify({ version: 1, files }, null, 2) + '\n');
      },
    },
  };
}
