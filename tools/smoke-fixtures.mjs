import assert from 'node:assert/strict';
import { createReadStream } from 'node:fs';
import path from 'node:path';

export const shellMarker = 'Order.PrivateDesktopShellFixture.v1';
export const scriptedAgentMarker = 'Order.IsolatedScriptedAgentFixture.v1';
export const editorMarker = 'Order.IsolatedSearchRecordingFixture.v1.c1d42f98';
export const systemDirectory = () => path.join(process.env.SystemRoot, 'System32');

export function fixtureEnvironment() {
  // Passing a synthetic USERPROFILE can prevent WebView2 from publishing
  // DevToolsActivePort. Point the app data, workspace and WebView2 paths at the fixture instead.
  const windowsVariables = [
    'SystemRoot', 'SystemDrive', 'windir', 'ComSpec', 'ProgramData',
    'ProgramFiles', 'ProgramFiles(x86)', 'ProgramW6432', 'CommonProgramFiles',
    'CommonProgramFiles(x86)', 'CommonProgramW6432', 'TEMP', 'TMP',
  ];
  const system = systemDirectory();
  return {
    ...Object.fromEntries(windowsVariables.filter((name) => process.env[name])
      .map((name) => [name, process.env[name]])),
    // Auto provider discovery must see only the private app-data directories
    // and Windows utility locations, even if the fixture config fails to load.
    Path: [system, path.join(system, 'WindowsPowerShell', 'v1.0')].join(path.delimiter),
  };
}

export async function requireFixture(executable, marker) {
  let tail = Buffer.alloc(0);
  for await (const chunk of createReadStream(executable, { highWaterMark: 512 * 1024 })) {
    const buffer = Buffer.concat([tail, chunk]);
    if (buffer.includes(marker)) return;
    tail = buffer.subarray(-(marker.length - 1));
  }
  assert.fail(`Build the current fixture for ${executable}. Missing marker ${marker}.`);
}
