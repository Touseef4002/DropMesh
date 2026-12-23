importScripts('/blake3.js');

onmessage = async ({data: {file, upload}}) => {
  try {
    const hash = await hashwasm.createBLAKE3();
    const chunk = 4 * 1024 * 1024;
    let index = 0;
    let sent = 0;
    const start = performance.now();
    let offset = upload ? upload.missing[0] : 0;
    do {
      const bytes = new Uint8Array(await file.slice(offset, offset + chunk).arrayBuffer());
      if (upload) {
        const response = await fetch('/api/chunk/' + offset, {
          method: 'PUT', headers: {'X-Transfer-Id': upload.id, 'X-BLAKE3': hash.init().update(bytes).digest()}, body: bytes
        });
        const final = index + 1 === upload.missing.length;
        if (response.status !== (final ? 201 : 202)) {
          if (response.status === 507) throw new Error('Check space and write access on the host, then resume.');
          if (response.status === 422) throw new Error('Verification failed. Select the original file and retry.');
          throw new Error('Upload interrupted. Resume here or pair again and select the original file.');
        }
        if (!final) {
          sent += bytes.length;
          const rate = sent * 1000 / Math.max(1, performance.now() - start);
          postMessage({sent, rate, expires: Number(response.headers.get('X-Expires'))});
          // Wait for the page to decide whether to send another chunk.
          await new Promise(resolve => { self.onmessage = resolve; });
        }
      } else {
        hash.update(bytes);
      }
      offset = upload ? upload.missing[++index] ?? file.size : offset + bytes.length;
    } while (offset < file.size);
    postMessage({result: upload ? 'saved' : hash.digest()});
  } catch (error) {
    postMessage({error: error instanceof TypeError ? 'Connection lost. Resume here or pair again and select the original file.' : error.message});
  }
};
