// Runs a pak builder's code (builder.wasm of a .builder file) for index.html's Game data, in this worker, with the
// functions it imports (ok_pak_common's module.rs; natively crates/kumite_builders): the picked files (FileReaderSync
// on slices, 1 MB read ahead) and the job's files in the site's storage (OPFS `making/`, through sync access handles).
// Message: {code, game, inputs: {id: {files: [[path, File]], skip: [the parts left out]}}} makes `making/pak`, with
// `update` of the game's old pak, the only input;
// {code, games: [ids], kept: {name: text}} tells what those games saved before they were paks. Replies {log} and
// {written: bytes} as it goes, then {done: true, saves: {game: [{name, data}]}} or {error, quota}.

// the module's numbers of the job's files: the pak, 48 work files, then one for each archive to unpack
const WORK_FILES = 48;

let files = [];   // the picked files, by number
let handles = []; // the job's files, by number
let kept = {};    // the page's storage, by name
let failed = null, saves = [], quota = false;
let memory, reply = new Uint8Array(0);

const bytes = (ptr, len) => new Uint8Array(memory.buffer, ptr >>> 0, len >>> 0);
const text = (ptr, len) => new TextDecoder().decode(bytes(ptr, len));
const says = (what) => { reply = new TextEncoder().encode(what); return reply.length; };
const message = (e) => (typeof e === 'string' ? e : e?.message ?? `${e}`);
// (below 0: the reason is so many bytes long)
const tries = (f) => (...a) => {
  try { return f(...a) ?? 0; } catch (e) {
    quota ||= e?.name === 'QuotaExceededError';
    return -says(message(e) || 'failed');
  }
};
const at = (id) => { const h = handles[id >>> 0]; if (!h) throw `there is no file ${id}`; return h; };

const reader = new FileReaderSync();
let ahead = { id: -1, at: 0, bytes: new Uint8Array(0) };
const own = {
  read: tries((id, from, ptr, len) => {
    const start = Number(from), end = start + (len >>> 0), file = files[id >>> 0];
    if (!file) throw 'there is no such file';
    if (ahead.id !== id || start < ahead.at || end > ahead.at + ahead.bytes.length) {
      ahead = { id, at: start, bytes: new Uint8Array(reader.readAsArrayBuffer(file.slice(start, Math.max(end, start + (1 << 20))))) };
      if (end > start + ahead.bytes.length) throw `${file.name} ends before byte ${end}`;
    }
    bytes(ptr, len).set(ahead.bytes.subarray(start - ahead.at, end - ahead.at));
  }),
  load: tries((id, from, ptr, len) => {
    if (at(id).read(bytes(ptr, len), { at: Number(from) }) !== len >>> 0) throw `a work file ends before byte ${from + BigInt(len >>> 0)}`;
  }),
  store: tries((id, to, ptr, len) => {
    if (at(id).write(bytes(ptr, len), { at: Number(to) }) !== len >>> 0) { quota = true; throw 'a write was cut short'; }
  }),
  size: (id) => BigInt(tries(() => at(id).getSize())()),
  cut: tries((id, len) => at(id).truncate(Number(len))),
  flush: tries((id) => at(id).flush()),
  say: (what, ptr, len) => {
    const said = text(ptr, len);
    if (what === 0) postMessage({ log: said });
    else if (what === 1) failed ??= said;
    else if (what === 2) saves = JSON.parse(said);
  },
  written: (n) => postMessage({ written: Number(n) }),
  kept: (ptr, len) => { const name = text(ptr, len); return Object.hasOwn(kept, name) ? says(kept[name]) : -1; },
  kept_names: (ptr, len) => { const start = text(ptr, len); return says(JSON.stringify(Object.keys(kept).filter((k) => k.startsWith(start)))); },
  reply: (ptr) => { bytes(ptr, reply.length).set(reply); },
};
// WASI, where Rust's library looks: nothing is there (8: no such folder; 52: not supported)
const none = (a, b) => { bytes(a, 4).fill(0); bytes(b, 4).fill(0); return 0; };
const wasi = {
  fd_prestat_get: () => 8, environ_get: () => 0, args_get: () => 0, environ_sizes_get: none, args_sizes_get: none,
  clock_time_get: (id, precision, ptr) => { bytes(ptr, 8).fill(0); return 0; },
  // what a converter prints
  fd_write: (fd, parts, n, wrote) => {
    let total = 0;
    for (let i = 0; i < n; i++) {
      const [ptr, len] = new Uint32Array(memory.buffer.slice(parts + i * 8, parts + i * 8 + 8));
      const said = text(ptr, len).trimEnd();
      if (said) console.info(said);
      total += len;
    }
    new DataView(memory.buffer).setUint32(wrote, total, true);
    return 0;
  },
  // (the same pak every time)
  random_get: (ptr, len) => { bytes(ptr, len).fill(0x5a); return 0; },
  proc_exit: (code) => { throw new Error(`the builder stopped itself (${code})`); },
};

// one of the module's functions, with what it is told
const run = async (module, name, told) => {
  const imports = { kumite_builder: own, wasi_snapshot_preview1: { ...wasi } };
  for (const i of WebAssembly.Module.imports(module)) if (i.module === 'wasi_snapshot_preview1') imports[i.module][i.name] ??= () => 52;
  const { exports: m } = await WebAssembly.instantiate(module, imports);
  memory = m.memory;
  let code;
  try {
    m._initialize?.();
    const data = new TextEncoder().encode(told);
    bytes(m.kumite_alloc(data.length), data.length).set(data);
    code = m[name]();
  } catch (e) { failed ??= message(e); }
  if (failed ?? code) throw failed ?? `the builder failed (${code})`;
};

// (a worker stopped lets go of its files a moment later)
const patiently = async (f) => {
  for (let n = 0; ; n++) {
    try { return await f(); } catch (e) {
      if (e?.name !== 'NoModificationAllowedError' || n >= 50) throw e;
      await new Promise((ok) => setTimeout(ok, 100));
    }
  }
};

onmessage = async ({ data: { code, game, update, inputs, games, kept: before } }) => {
  let answer;
  try {
    const module = await WebAssembly.compile(code);
    if (games) {
      kept = before;
      const all = {};
      for (const g of games) { await run(module, 'kumite_old_saves', g); all[g] = saves; saves = []; }
      answer = { done: true, saves: all };
    } else {
      const root = await navigator.storage.getDirectory();
      await patiently(() => root.removeEntry('making', { recursive: true })).catch((e) => { if (e?.name !== 'NotFoundError') throw e; });
      const dir = await root.getDirectoryHandle('making', { create: true });
      const names = ['pak', ...Array.from({ length: WORK_FILES + Object.keys(inputs).length }, (_, i) => `${i + 1}`)];
      for (const name of names) handles.push(await (await dir.getFileHandle(name, { create: true })).createSyncAccessHandle());
      const number = (f) => [files.push(f) - 1, f.size];
      const copied = Object.entries(inputs).map(([k, i]) => [k, { files: Object.fromEntries(i.files.map(([path, f]) => [path, number(f)])), skip: i.skip }]);
      await run(module, update ? 'kumite_update' : 'kumite_build', JSON.stringify({ game, inputs: Object.fromEntries(copied) }));
      answer = { done: true };
    }
  } catch (e) {
    answer = { error: message(e), quota: quota || e?.name === 'QuotaExceededError' };
  } finally {
    for (const h of handles) h.close();
  }
  postMessage(answer);
};
