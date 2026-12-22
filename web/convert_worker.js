// A game's pak made in this browser (index.html's Game data): kumite_convert_web in wasm (pkg/, web/build.sh), one
// thread, with the functions it imports: the picked files (FileReaderSync on slices, 1 MB read ahead), the job's files
// in the site's storage (OPFS `making/`, through sync access handles, by number: kumite_convert_web says which) and
// the log. Message: {game, inputs: {id: {files: [[path, File]], skip: [the parts left out]}}}; replies {log} and
// {written: bytes} as it goes, then {done: true} (the pak is making/pak) or {error, quota}.
const ready = import('./pkg/kumite_convert_web.js').then(async (m) => { await m.default(); return m; });

let files = [];   // the picked files, by id
let handles = []; // the job's files, by number
const reader = new FileReaderSync();
let ahead = { id: -1, at: 0, bytes: new Uint8Array(0) };
// (Rust gets "Name: message" strings: a QuotaExceededError keeps its name)
const message = (e) => (typeof e === 'string' ? e : `${e?.name}: ${e?.message}`);
const wrap = (f) => (...a) => { try { return f(...a); } catch (e) { throw message(e); } };
Object.assign(self, {
  okc_input_name: (id) => files[id].name,
  okc_input_size: (id) => files[id].size,
  okc_input_read: wrap((id, at, buf) => {
    const end = at + buf.length;
    if (ahead.id !== id || at < ahead.at || end > ahead.at + ahead.bytes.length) {
      const slice = files[id].slice(at, Math.max(end, at + (1 << 20)));
      ahead = { id, at, bytes: new Uint8Array(reader.readAsArrayBuffer(slice)) };
      if (end > at + ahead.bytes.length) throw `${files[id].name} ends before byte ${end}`;
    }
    buf.set(ahead.bytes.subarray(at - ahead.at, end - ahead.at));
  }),
  okc_store_read: wrap((s, at, buf) => {
    if (handles[s].read(buf, { at }) !== buf.length) throw `a work file ends before byte ${at + buf.length}`;
  }),
  okc_store_write: wrap((s, at, data) => {
    if (handles[s].write(data, { at }) !== data.length) throw 'QuotaExceededError: a write was cut short';
  }),
  okc_store_size: wrap((s) => handles[s].getSize()),
  okc_store_truncate: wrap((s, len) => handles[s].truncate(len)),
  okc_store_flush: wrap((s) => handles[s].flush()),
  okc_log: (line) => postMessage({ log: line }),
  okc_written: (bytes) => postMessage({ written: bytes }),
  okc_panic: (m) => postMessage({ log: m }),
});

// (a worker stopped lets go of its files a moment later)
const patiently = async (f) => {
  for (let tries = 0; ; tries++) {
    try { return await f(); } catch (e) {
      if (e?.name !== 'NoModificationAllowedError' || tries >= 50) throw e;
      await new Promise((ok) => setTimeout(ok, 100));
    }
  }
};

onmessage = async ({ data: { game, inputs } }) => {
  let reply;
  try {
    const root = await navigator.storage.getDirectory();
    await patiently(() => root.removeEntry('making', { recursive: true })).catch((e) => { if (e?.name !== 'NotFoundError') throw e; });
    const dir = await root.getDirectoryHandle('making', { create: true });
    const unpacked = Object.keys(inputs).length;
    const names = ['pak', 'work', 'index', ...Array.from({ length: unpacked }, (_, i) => `unpacked${i}`)];
    for (const name of names) handles.push(await (await dir.getFileHandle(name, { create: true })).createSyncAccessHandle());
    const id = (f) => files.push(f) - 1;
    const copied = Object.entries(inputs).map(([k, i]) => [k, { files: Object.fromEntries(i.files.map(([path, f]) => [path, id(f)])), skip: i.skip }]);
    const { build } = await ready;
    build(JSON.stringify({ game, unpacked, inputs: Object.fromEntries(copied) }));
    reply = { done: true };
  } catch (e) {
    const error = message(e);
    reply = { error, quota: /QuotaExceededError/.test(error) };
  } finally {
    for (const h of handles) h.close();
  }
  postMessage(reply);
};
