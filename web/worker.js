importScripts('/blake3.js');

onmessage = async ({data: {file, upload}}) => {
  try {
    const hash = await hashwasm.createBLAKE3();
    const chunk = 4 * 1024 * 1024;
    let index = 0;
    let offset = upload ? upload.missing[0] : 0;
    do {
      const bytes = new Uint8Array(await file.slice(offset, offset + chunk).arrayBuffer());
      if (upload) {
        const response = await fetch('/api/chunk/' + offset, {
          method: 'PUT', headers: {'X-Transfer-Id': upload.id, 'X-BLAKE3': hash.init().update(bytes).digest()}, body: bytes
        });
        const final = index + 1 === upload.missing.length;
        if (response.status !== (final ? 201 : 202)) {
          throw new Error('Upload stopped. Check the host and request a new transfer.');
        }
      } else {
        hash.update(bytes);
      }
      offset = upload ? upload.missing[++index] ?? file.size : offset + bytes.length;
      postMessage({percent: file.size ? Math.floor(100 * offset / file.size) : 100});
    } while (offset < file.size);
    postMessage({result: upload ? 'saved' : hash.digest()});
  } catch (error) {
    postMessage({error: error.message});
  }
};
