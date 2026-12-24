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
        upload.expires = data.expires;
        const remaining = upload.remaining - data.sent;
        const percent = Math.floor(100 * (file.size - remaining) / file.size);
        progress.value = percent;
        speed.textContent = percent + '% · ' + (data.rate / 1e6).toFixed(1) + ' MB/s · about ' +
          Math.ceil(remaining / data.rate) + ' s left';
        if (stop) {
          worker.terminate();
          resolve(stop);
        } else {
          worker.postMessage('next');
        }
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
const pause = byId('pause');
const cancel = byId('cancel');
const progress = byId('progress');
const speed = byId('speed');
const statusText = byId('sent');
let plan, stop;

source.onchange = () => {
  const file = source.files[0];
  send.disabled = !file || file.size > 1024 ** 3;
  send.textContent = 'Send file';
  progress.hidden = true;
  speed.textContent = '';
  statusText.textContent = file && send.disabled ? 'Choose a file up to 1 GiB.' : '';
};

function stopAfterChunk(action) {
  stop = action;
  pause.disabled = cancel.disabled = true;
  statusText.textContent = 'Finishing the current chunk…';
}

pause.onclick = () => stopAfterChunk('pause');
cancel.onclick = async () => {
  if (!pause.hidden) return stopAfterChunk('cancel');
  cancel.disabled = send.disabled = source.disabled = true;
  statusText.textContent = plan ? 'Cancelling…' : 'Approve removal of the partial file on the host.';
  try {
    const response = await fetch('/api/offer', {
      method: 'DELETE', headers: plan ? {'X-Transfer-Id': plan.id} : {}
    });
    if (!response.ok) throw new Error();
    plan = null;
    cancel.hidden = progress.hidden = true;
    speed.textContent = '';
    send.textContent = 'Send file';
    statusText.textContent = 'Upload cancelled. Partial file removed.';
  } catch {
    statusText.textContent = 'Removal unconfirmed. Check the host and retry.';
  } finally {
    cancel.disabled = source.disabled = false;
    send.disabled = !source.files[0] || source.files[0].size > 1024 ** 3;
  }
};

send.onclick = async () => {
  const file = source.files[0];
  source.disabled = send.disabled = cancel.disabled = true;
  stop = null;
  speed.textContent = '';
  try {
    statusText.textContent = 'Preparing file…';
    const digest = await processFile(file);
    statusText.textContent = 'Waiting for the host to accept this file…';
    const response = await fetch('/api/offer', {
      method: 'POST', headers: {'Content-Type': 'application/json'},
      body: JSON.stringify({name: file.name, size: file.size, digest})
    });
    if (response.status === 412) {
      plan = null;
      cancel.hidden = false;
      throw new Error('File differs from the interrupted upload. Select the original or cancel the previous upload.');
    }
    if (response.status === 401) throw new Error('Session ended. Pair again and select the original file.');
    if (response.status === 507) throw new Error('Check space and write access on the host, then retry.');
    if (![200, 201, 202].includes(response.status)) throw new Error(response.status === 409
      ? 'Could not confirm this file. Check the saved copy on the host before retrying.' : 'File not accepted. Check with the host.');
    if (response.status === 202) {
      plan = await response.json();
      plan.remaining = plan.missing.reduce((n, offset) => n + Math.min(4194304, file.size - offset), 0);
      progress.value = file.size ? 100 * (1 - plan.remaining / file.size) : 0;
      progress.hidden = false;
      send.hidden = true;
      pause.hidden = cancel.hidden = pause.disabled = cancel.disabled = false;
      statusText.textContent = plan.remaining < file.size ? 'Resuming upload…' : 'Sending file…';
      const result = await processFile(file, plan);
      pause.hidden = true;
      if (result === 'cancel') return await cancel.onclick();
      if (result === 'pause') {
        speed.textContent = Math.floor(progress.value) + '% saved';
        statusText.textContent = 'Paused. Resume before ' + new Date(plan.expires * 1000).toLocaleString() + '.';
        send.textContent = 'Resume';
        send.disabled = source.disabled = false;
        return;
      }
    }
    plan = null;
    cancel.hidden = progress.hidden = true;
    speed.textContent = '';
    statusText.textContent = response.status === 200
      ? 'Already saved and verified on the host. No file data was resent.'
      : 'Saved and verified on the host. Start a new session to send another file.';
  } catch (error) {
    speed.textContent = '';
    statusText.textContent = error instanceof TypeError ? 'Connection lost. Reconnect and select the original file.' : error.message;
    if (plan) send.textContent = 'Resume';
    source.disabled = send.disabled = false;
  } finally {
    pause.hidden = true;
    send.hidden = cancel.disabled = false;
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
