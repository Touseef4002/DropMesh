import assert from 'node:assert/strict';
import {execFileSync, spawn} from 'node:child_process';
import {createHash, randomBytes, X509Certificate} from 'node:crypto';
import {once} from 'node:events';
import {createReadStream, mkdtempSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import https from 'node:https';
import {tmpdir} from 'node:os';
import {join, resolve} from 'node:path';
import {createInterface} from 'node:readline';
import {chromium} from 'playwright-core';

const dir = mkdtempSync(join(tmpdir(), 'dropmesh-'));
const binary = resolve('target/debug/dropmesh' + (process.platform === 'win32' ? '.exe' : ''));
const output = join(dir, 'received.bin');
const downloaded = join(dir, 'downloaded.bin');
const source = join(dir, 'lecture.bin');
const upload = join(dir, 'notes.bin');
const errors = [];
let browser, host;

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
  host = spawn(binary, ['127.0.0.1:0', 'cert.pem', 'key.pem', source, output],
    {cwd: dir, stdio: ['pipe', 'pipe', 'inherit']});
  const lines = createInterface({input: host.stdout})[Symbol.asyncIterator]();
  const origin = (await lines.next()).value.split(' ')[1];
  const invite = (await lines.next()).value;
  await lines.next();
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
    if (m.type() === 'error' && !/status of (401|403|410) /.test(m.text())) errors.push(m.text());
  });
  await page.goto(origin + '/#' + invite);
  assert.equal(page.url(), origin + '/');
  assert.equal(await page.inputValue('#invite'), invite);
  if (process.env.DROPMESH_SCREENSHOTS) await page.screenshot({path: 'target/join.png'});
  await page.fill('#invite', '');
  await page.fill('#invite', invite);
  await page.press('#invite', 'Enter');
  await page.waitForSelector('#code:not(:empty)');
  assert.ok((await lines.next()).value.includes(await page.textContent('#code')));
  host.stdin.write('yes\n');
  await page.waitForSelector('#session');
  const [cookie] = await page.context().cookies();
  assert.ok(cookie.secure && cookie.httpOnly && cookie.sameSite === 'Strict');
  const headers = {Cookie: cookie.name + '=' + cookie.value};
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
  assert.match((await lines.next()).value, /Receive .*notes.bin/);
  host.stdin.write('no\n');
  await page.getByText(/^File not accepted/).waitFor();
  await page.click('#send');
  assert.match((await lines.next()).value, /Receive .*notes.bin/);
  host.stdin.write('yes\n');
  await page.getByText(/^Saved and verified/).waitFor();
  assert.equal(await digest(output), await digest(upload));
  console.log('Decline and 100 MB upload verified');
  const exit = once(host, 'exit');
  await page.click('#disconnect');
  await page.getByText(/^Disconnected/).waitFor();
  assert.equal((await exit)[0], 0);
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
