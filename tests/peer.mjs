import assert from 'node:assert/strict';
import {execFileSync, spawn} from 'node:child_process';
import {randomBytes} from 'node:crypto';
import {once} from 'node:events';
import {existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join, resolve} from 'node:path';
import {createInterface} from 'node:readline';

const dir = mkdtempSync(join(tmpdir(), 'dropmesh-peer-'));
const bin = resolve('target', process.argv.includes('--release') ? 'release' : 'debug', 'dropmesh.exe');
const children = new Set();
function run(...args) {
  const child = spawn(bin, args, {cwd: dir, timeout: 30000});
  children.add(child);
  const exit = once(child, 'close').then(([code]) => { children.delete(child); return code; });
  const lines = createInterface({input: child.stdout})[Symbol.asyncIterator]();
  let errors = '';
  child.stderr.on('data', data => errors += data);
  return {exit, errors: () => errors, reply: answer => child.stdin.write(answer + '\n'), async next() {
    const line = await lines.next();
    assert.ok(!line.done, 'Unexpected exit ' + errors);
    return line.value;
  }};
}

async function trial(direction, size, decline = false) {
  const bytes = randomBytes(size);
  const source = 'résumé.bin', destination = join(dir, direction + size + '.bin');
  writeFileSync(join(dir, source), bytes);
  const host = run('--desktop','127.0.0.1:0','cert.pem','key.pem',source,direction === 'send' ? destination : 'unused.bin');
  const url = new URL((await host.next()).slice(6));
  assert.match(await host.next(), /^qr [01]+$/);
  const fingerprint = await host.next();
  const start = async () => {
    const client = run('--join', url.host, direction, direction === 'send' ? source : destination);
    client.reply(url.hash.slice(1));
    assert.equal(await client.next(), 'approve Match host ' + fingerprint);
    return client;
  };
  const reject = await start();
  reject.reply('no');
  assert.equal(await reject.exit, 1);
  assert.ok(!existsSync(destination));
  const client = await start();
  client.reply('yes');
  const code = (await client.next()).match(/^pairing (\d{6})$/)[1];
  assert.equal(await host.next(), 'approve Pair browser showing ' + code + '?');
  host.reply('yes');
  assert.equal(await host.next(), 'paired');
  assert.equal(await client.next(), 'paired');
  const receiver = direction === 'send' ? host : client;
  assert.match(await receiver.next(), /^approve Receive "résumé.bin"/);
  receiver.reply(decline ? 'no' : 'yes');
  assert.equal(await client.exit, decline ? 1 : 0, client.errors());
  assert.equal(await host.exit, 0);
  if (decline) assert.ok(!existsSync(destination));
  else assert.deepEqual(readFileSync(destination), bytes);
  console.log(direction, size, decline ? 'declined' : 'verified');
}
try {
  execFileSync('openssl', ['req','-x509','-newkey','rsa:2048','-nodes','-keyout','key.pem',
    '-out','cert.pem','-days','1','-subj','/CN=localhost','-addext','subjectAltName=IP:127.0.0.1'],
    {cwd:dir, stdio:'pipe'});
  for (const direction of ['receive','send']) {
    await trial(direction, 27, true);
    await trial(direction, 0);
    await trial(direction, 9_000_001);
  }
} finally {
  await Promise.all([...children].map(child => { const done = once(child,'close'); child.kill(); return done; }));
  rmSync(dir, {recursive:true, force:true});
}
