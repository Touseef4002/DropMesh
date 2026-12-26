import assert from 'node:assert/strict';
import {execFileSync, spawn} from 'node:child_process';
import {createHash, randomBytes, X509Certificate} from 'node:crypto';
import {once} from 'node:events';
import {createReadStream, existsSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync} from 'node:fs';
import https from 'node:https';
import {buffer} from 'node:stream/consumers';
import {tmpdir} from 'node:os';
import {join, resolve} from 'node:path';
import {createInterface} from 'node:readline';
import {chromium} from 'playwright-core';

const dir = mkdtempSync(join(tmpdir(), 'dropmesh-'));
const desktop = process.argv.includes('--desktop');
const binary = resolve('target/' + (process.argv.includes('--release') ? 'release' : 'debug') +
  '/dropmesh' + (process.platform === 'win32' ? '.exe' : ''));
const output = join(dir, 'received.bin');
const downloaded = join(dir, 'downloaded.bin');
const source = join(dir, 'lecture.bin');
const upload = join(dir, 'notes.bin');
const errors = [];
let browser, host, origin, invite, lines;

async function startHost() {
  host = spawn(binary, [...(desktop ? ['--desktop'] : []), '127.0.0.1:0', 'cert.pem', 'key.pem', source, output],
    {cwd: dir, stdio: ['pipe', 'pipe', 'inherit']});
  lines = createInterface({input: host.stdout})[Symbol.asyncIterator]();
  if (desktop) {
    const ready = (await lines.next()).value;
    assert.match(ready, /^ready https:\/\/127\.0\.0\.1:\d+\/#\w{32}$/);
    const url = new URL(ready.slice(6));
    origin = url.origin;
    invite = url.hash.slice(1);
    assert.match((await lines.next()).value, /^qr [01]+$/);
    assert.match((await lines.next()).value, /^fingerprint( [0-9a-f]{4}){6}$/);
    return;
  }
  origin = (await lines.next()).value.split(' ')[1];
  invite = (await lines.next()).value;
  await lines.next();
}

async function nextPrompt() {
  for (;;) {
    const {value, done} = await lines.next();
    assert.ok(!done, 'host closed before approval');
    if (!desktop || value.startsWith('approve ')) return value;
    assert.match(value, /^(paired|progress \d+ \d+|cancelled|confirmed|failed)$/);
  }
}

async function digest(file) {
  const hash = createHash('sha256');
  for await (const data of createReadStream(file)) hash.update(data);
  return hash.digest('hex');
}

try {
  execFileSync('openssl', ['req', '-x509', '-newkey', 'rsa:2048', '-nodes',
    '-keyout', 'key.pem', '-out', 'cert.pem', '-days', '1', '-subj', '/CN=localhost',
    '-addext', 'subjectAltName=IP:127.0.0.1'], {cwd: dir, stdio: 'pipe'});
  const ca = readFileSync(join(dir, 'cert.pem'));
  const key = new X509Certificate(ca).publicKey.export({type: 'spki', format: 'der'});
  const pin = createHash('sha256').update(key).digest('base64');
  writeFileSync(source, randomBytes(100_000_000));
  writeFileSync(upload, randomBytes(100_000_000));
  await startHost();
  function request(path, headers = {}, trust = ca) {
    return new Promise((resolve, reject) => {
      https.get(origin + path, {ca: trust, headers, agent: false}, response => {
        response.resume();
        resolve(response);
      }).on('error', reject);
    });
  }
  await assert.rejects(request('/', {}, []), {code: 'DEPTH_ZERO_SELF_SIGNED_CERT'});
  assert.equal((await request('/api/download')).statusCode, 401);
  assert.equal((await request('/')).statusCode, 200);
  console.log('TLS trust and unauthenticated access checked');

  // Pin only this run's disposable certificate in an isolated browser.
  browser = await chromium.launch({channel: process.env.BROWSER || 'chrome',
    args: ['--ignore-certificate-errors-spki-list=' + pin]});
  const page = await browser.newPage({viewport: {width: 390, height: 844}});
  page.on('pageerror', e => errors.push(e.message));
  page.on('request', r => { if (r.url().startsWith('http') && !r.url().startsWith(origin + '/')) errors.push(r.url()); });
  page.on('console', m => {
    if (m.type() === 'error' && !/status of (401|403|409|410|412) /.test(m.text())) errors.push(m.text());
  });
  await page.goto(origin + '/#' + invite);
  assert.equal(page.url(), origin + '/');
  assert.equal(await page.inputValue('#invite'), invite);
  if (process.env.DROPMESH_SCREENSHOTS) await page.screenshot({path: 'target/join.png'});
  await page.fill('#invite', '');
  await page.fill('#invite', invite);
  await page.press('#invite', 'Enter');
  await page.waitForSelector('#code:not(:empty)');
  assert.ok((await nextPrompt()).includes(await page.textContent('#code')));
  host.stdin.write('yes\n');
  await page.waitForSelector('#session');
  const [cookie] = await page.context().cookies();
  assert.ok(cookie.secure && cookie.httpOnly && cookie.sameSite === 'Strict');
  const headers = {Cookie: cookie.name + '=' + cookie.value};
  await Promise.all([0, 1_234_567, 44_444_444, 98_000_000].map(async start => {
    const end = start + 1_000_000;
    const response = await new Promise((resolve, reject) => {
      https.get(origin + '/api/download', {
        ca, headers: {...headers, Range: 'bytes=' + start + '-' + (end - 1)}
      }, resolve).on('error', reject);
    });
    assert.equal(response.statusCode, 206);
    const expected = await buffer(createReadStream(source, {start, end: end - 1}));
    assert.deepEqual(await buffer(response), expected);
  }));
  console.log('Concurrent download ranges matched the source');
  const partial = await request('/api/download', {...headers, Range: 'bytes=0-99'});
  assert.equal(partial.statusCode, 206);
  assert.equal(partial.headers['content-range'], 'bytes 0-99/100000000');
  assert.equal((await request('/api/download', {...headers, Range: 'bytes=100000000-'})).statusCode, 416);
  assert.equal(await page.evaluate(async invite => (await fetch('/join', {method: 'POST', body: invite + ':123456'})).status, invite), 410);
  for (const width of [390, 1024]) {
    await page.setViewportSize({width, height: 900});
    assert.ok(await page.evaluate(() => document.body.scrollWidth <= innerWidth));
    if (process.env.DROPMESH_SCREENSHOTS) await page.screenshot({path: 'target/session-' + width + '.png', fullPage: true});
  }
  const event = page.waitForEvent('download');
  await page.click('#download');
  await (await event).saveAs(downloaded);
  assert.equal(await digest(downloaded), await digest(source));
  await page.setInputFiles('#verify', upload);
  await page.getByText(/^Mismatch/).waitFor();
  await page.setInputFiles('#verify', downloaded);
  await page.getByText(/^Verified\./).waitFor();
  console.log('100 MB download and local mismatch/verification checked');
  await page.setInputFiles('#source', upload);
  await page.click('#send');
  assert.match(await nextPrompt(), /Receive .*notes.bin/);
  host.stdin.write('no\n');
  await page.getByText(/^File not accepted/).waitFor();
  async function approveUpload() {
    await page.click('#send');
    assert.match(await nextPrompt(), /Receive .*notes.bin/);
    host.stdin.write('yes\n');
  }
  const chunk = 4 * 1024 * 1024;
  const offsets = [];
  let interruptAt, loseFinalReply = false;
  await page.context().route('**/api/chunk/*', async route => {
    const offset = Number(route.request().url().split('/').pop());
    if (offset === interruptAt) {
      interruptAt = undefined;
      return route.abort('failed');
    }
    offsets.push(offset);
    if (loseFinalReply && offset === 23 * chunk) {
      // Deliver the last PUT with the browser's cookie, then drop only the response.
      const request = route.request();
      const headers = await request.allHeaders();
      const status = await new Promise((resolve, reject) => {
        https.request(request.url(), {
          method: 'PUT', ca, agent: false,
          headers: {origin, cookie: headers.cookie, 'x-blake3': headers['x-blake3'],
            'x-transfer-id': headers['x-transfer-id']}
        }, res => {
          res.resume();
          resolve(res.statusCode);
        }).on('error', reject).end(request.postDataBuffer());
      });
      assert.equal(status, 201);
      return route.abort('failed');
    }
    await route.continue();
  });
  await approveUpload();
  await page.click('#pause');
  await page.getByText(/^Paused\. Resume before/).waitFor();
  const paused = offsets.length;
  assert.ok(paused > 0 && paused < 24);
  assert.ok(!existsSync(output));
  await approveUpload();
  await page.click('#cancel');
  await page.getByText(/^Upload cancelled/).waitFor();
  assert.equal(offsets[paused], paused * chunk);
  assert.ok(!readdirSync(dir).some(name => name.endsWith('.part')));
  console.log('Pause, resume and partial file removal checked');

  offsets.length = 0;
  interruptAt = 10 * chunk;
  await approveUpload();
  await page.getByText(/^Connection lost/).waitFor();
  assert.deepEqual(offsets, Array.from({length: 10}, (_, i) => i * chunk));
  assert.ok(!existsSync(output));
  async function restartAndPair() {
    const stopped = once(host, 'exit');
    host.kill();
    await stopped;
    assert.deepEqual(readdirSync(dir).filter(name => name.startsWith('.tmp')), []);
    await startHost();
    assert.equal((await request('/api/offer', headers)).statusCode, 401);
    await page.goto(origin + '/#' + invite);
    await page.press('#invite', 'Enter');
    await page.waitForSelector('#code:not(:empty)');
    assert.ok((await nextPrompt()).includes(await page.textContent('#code')));
    host.stdin.write('yes\n');
    await page.waitForSelector('#session');
  }
  await restartAndPair();

  // Same name and length, different content.
  const changed = readFileSync(upload);
  changed[0] ^= 1;
  writeFileSync(upload, changed);
  await page.setInputFiles('#source', upload);
  await approveUpload();
  await page.getByText(/^File differs/).waitFor();
  assert.equal(offsets.length, 10);
  changed[0] ^= 1;
  writeFileSync(upload, changed);
  await page.setInputFiles('#source', upload);
  loseFinalReply = true;
  await approveUpload();
  await page.getByText(/^Connection lost/).waitFor({timeout: 60000});
  if (desktop) {
    for (let i = 10; i < 24; i++) {
      assert.equal((await lines.next()).value, 'progress ' + i * chunk + ' 100000000');
    }
    assert.equal((await lines.next()).value, 'saved');
  } else {
    assert.match((await lines.next()).value, /Saved and verified/);
  }
  async function confirmUpload() {
    await page.click('#send');
    assert.match(await nextPrompt(), /Confirm previously saved .*notes.bin/);
    host.stdin.write('yes\n');
  }
  await confirmUpload();
  await page.getByText(/^Already saved and verified/).waitFor();
  await restartAndPair();
  await page.setInputFiles('#source', upload);
  await confirmUpload();
  await page.getByText(/^Already saved and verified/).waitFor();
  console.log('Lost final acknowledgement recovered in-session and after host restart');
  assert.deepEqual(offsets, Array.from({length: 24}, (_, i) => i * chunk));
  const resent = offsets.slice(10).reduce((n, offset) => n + Math.min(chunk, 100_000_000 - offset), 0);
  assert.equal(resent, 58_056_960);
  console.log('Forced restart, fresh approval and changed file rejection checked. Resumed with', resent, 'bytes');
  assert.equal(await digest(output), await digest(upload));
  console.log('Decline and 100 MB upload verified');
  const exit = once(host, 'exit');
  await page.click('#disconnect');
  await page.getByText(/^Disconnected/).waitFor();
  assert.equal((await exit)[0], 0);
  if (desktop) {
    await startHost();
    const stopped = once(host, 'exit');
    host.stdin.end();
    assert.equal((await stopped)[0], 0);
  }
  assert.deepEqual(errors, []);
  console.log('Session closed, no external page requests');
} finally {
  await browser?.close();
  if (host && host.exitCode === null && !host.signalCode) {
    const exit = once(host, 'exit');
    host.kill();
    await exit;
  }
  rmSync(dir, {recursive: true, force: true});
}
