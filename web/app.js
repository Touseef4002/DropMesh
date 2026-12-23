const byId = id => document.getElementById(id);
byId('address').textContent = location.host;
if (location.hash) {
  const invite = location.hash.slice(1);
  history.replaceState(null, '', location.pathname);
  if (/^[a-f0-9]{32}$/.test(invite)) byId('invite').value = invite;
}

async function connect() {
  const response = await fetch('/api/offer');
  if (response.status === 401) return;
  if (!response.ok) throw new Error('Could not read the host offer.');
  const file = await response.json();
  byId('name').textContent = file.name;
  byId('size').textContent = file.size.toLocaleString() + ' bytes';
  byId('digest').textContent = file.digest;
  byId('pair').hidden = true;
  byId('session').hidden = false;
  byId('session').querySelector('h1').focus();
}

byId('join').onsubmit = async event => {
  event.preventDefault();
  const button = event.target.querySelector('button');
  button.disabled = true;
  const code = String(crypto.getRandomValues(new Uint32Array(1))[0] % 1000000).padStart(6, '0');
  byId('code').textContent = code;
  byId('pairStatus').textContent = 'Check this code on the host, then approve the connection there.';
  try {
    const response = await fetch('/join', {
      method: 'POST', body: byId('invite').value.toLowerCase() + ':' + code
    });
    if (!response.ok) throw new Error(response.status === 410 ? 'Invitation closed. Restart the host for a new one.' : 'Check the invitation and host approval.');
    byId('invite').value = '';
    await connect();
    if (byId('session').hidden) throw new Error('Session unavailable. Allow cookies and restart the host.');
  } catch (error) {
    byId('code').textContent = '';
    byId('pairStatus').textContent = error.message;
    button.disabled = false;
  }
};

function processFile(file, upload = false) {
  return new Promise((resolve, reject) => {
    const worker = new Worker('/worker.js');
    function fail(message) {
      worker.terminate();
      reject(new Error(message));
    }
    worker.onerror = () => fail('File processing failed. Keep this page open and retry.');
    worker.onmessage = ({data}) => {
      if (data.error) return fail(data.error);
      if (data.result) {
        worker.terminate();
        resolve(data.result);
      } else if (upload) {
        byId('progress').value = data.percent;
      }
    };
    worker.postMessage({file, upload});
  });
}

byId('verify').onchange = async ({target}) => {
  const file = target.files[0];
  if (!file) return;
  target.disabled = true;
  const status = byId('checked');
  status.textContent = 'Checking the saved copy…';
  try {
    status.textContent = await processFile(file) === byId('digest').textContent
      ? 'Verified. The saved copy matches the host file.'
      : 'Mismatch. Select the correct copy or download it again.';
  } catch (error) {
    status.textContent = error.message;
  } finally {
    target.value = '';
    target.disabled = false;
  }
};

const source = byId('source');
const send = byId('send');
source.onchange = () => {
  const file = source.files[0];
  send.disabled = !file || file.size > 1024 ** 3;
  byId('sent').textContent = file && send.disabled ? 'Choose a file up to 1 GiB.' : '';
};

send.onclick = async () => {
  const file = source.files[0];
  const status = byId('sent');
  source.disabled = send.disabled = true;
  try {
    status.textContent = 'Preparing file…';
    const digest = await processFile(file);
    status.textContent = 'Waiting for the host to accept this file…';
    const response = await fetch('/api/offer', {
      method: 'POST', headers: {'Content-Type': 'application/json'},
      body: JSON.stringify({name: file.name, size: file.size, digest})
    });
    if (response.status === 412) throw new Error('Select the original file to resume the previous upload.');
    if (![201, 202].includes(response.status)) throw new Error(response.status === 409
      ? 'Destination in use. Restart the host with a new output file.' : 'File not accepted. Check with the host.');
    status.textContent = 'Sending file…';
    byId('progress').value = 0;
    byId('progress').hidden = false;
    if (response.status === 202) await processFile(file, await response.json());
    status.textContent = 'Saved and verified on the host. Start a new session to send another file.';
  } catch (error) {
    status.textContent = error.message;
    source.disabled = send.disabled = false;
  } finally {
    byId('progress').hidden = true;
  }
};

byId('disconnect').onclick = async () => {
  try {
    const response = await fetch('/api/disconnect', {method: 'POST'});
    if (!response.ok) throw new Error();
    byId('session').hidden = true;
    byId('ended').textContent = 'Disconnected. Restart the host for a new session.';
  } catch {
    byId('ended').textContent = 'Could not confirm disconnection. Stop sharing on the host.';
  }
};

connect().catch(error => { byId('pairStatus').textContent = error.message; });
