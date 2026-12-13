// Real Gemini ACP process against a local model endpoint with synthetic credentials.
import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';

const entry = path.resolve(
  process.argv[2] ?? 'target/test-agents/node_modules/@google/gemini-cli/bundle/gemini.js',
);
const probe = path.resolve('target/debug/examples/provider_probe.exe');
const root = await mkdtemp(path.join(tmpdir(), 'order-gemini-'));
let requests = 0,
  sawImage = false;
const server = createServer(async (req, res) => {
  const data = [];
  for await (const part of req) data.push(part);
  const body = JSON.parse(Buffer.concat(data).toString() || '{}');
  if (req.url.includes(':countTokens')) {
    res.writeHead(200, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({ totalTokens: 8 }));
    return;
  }
  if (!/:(streamGenerateContent|generateContent)/.test(req.url)) {
    res.writeHead(404);
    res.end();
    return;
  }
  requests++;
  sawImage ||= JSON.stringify(body.contents).includes('image/png');
  const response = {
    candidates: [
      { index: 0, content: { role: 'model', parts: [{ text: 'BASIL RED' }] }, finishReason: 'STOP' },
    ],
    usageMetadata: { promptTokenCount: 8, candidatesTokenCount: 3, totalTokenCount: 11 },
  };
  if (req.url.includes('streamGenerateContent')) {
    res.writeHead(200, { 'Content-Type': 'text/event-stream' });
    res.end('data: ' + JSON.stringify(response) + '\n\n');
  } else {
    res.writeHead(200, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify(response));
  }
});
try {
  await mkdir(path.join(root, '.gemini'));
  await writeFile(
    path.join(root, '.gemini', 'settings.json'),
    JSON.stringify({
      security: { auth: { selectedType: 'gemini-api-key' } },
      general: { enableAutoUpdate: false, enableAutoUpdateNotification: false },
      privacy: { usageStatisticsEnabled: false },
    }),
  );
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  const env = {
    SystemRoot: process.env.SystemRoot,
    PATH: process.env.PATH,
    ComSpec: process.env.ComSpec,
    USERPROFILE: root,
    HOME: root,
    APPDATA: root,
    LOCALAPPDATA: root,
    TEMP: root,
    TMP: root,
    GEMINI_API_KEY: 'fixture-only',
    GOOGLE_GEMINI_BASE_URL: 'http://127.0.0.1:' + server.address().port,
    GEMINI_CLI_TRUST_WORKSPACE: 'true',
  };
  const child = spawn(probe, ['gemini', entry, '--resume'], {
    cwd: root,
    env,
    windowsHide: true,
    stdio: ['ignore', 'inherit', 'inherit'],
  });
  const [code] = await once(child, 'exit');
  assert.equal(code, 0);
  assert.ok(
    requests >= 2 && sawImage,
    'real CLI sent a multimodal prompt and follow-up to the loopback endpoint',
  );
  console.log(
    'PASS upstream Gemini ACP session, image input, streamed reply and resume with local model fixture',
  );
} finally {
  server.closeAllConnections();
  server.close();
  await rm(root, { recursive: true, force: true, maxRetries: 8, retryDelay: 150 });
}
