// A WASI (preview 1) host small enough to read, for one program: soma.wasm.
// The file system is in memory — a Map from absolute path to node — and
// outlives a run, so what a program stores (.soma_data/) is there at the next.
// No network, no process, no clock but the browser's.
//
// Used by worker.js in the browser and by tools/try_wasm_test.mjs under Node.

const E = { OK: 0, BADF: 8, EXIST: 20, INVAL: 28, ISDIR: 31, NOENT: 44, NOSYS: 52, NOTDIR: 54, NOTEMPTY: 55, NOTSUP: 58 };
const FT = { CHAR: 2, DIR: 3, FILE: 4 };
const O = { CREAT: 1, DIRECTORY: 2, EXCL: 4, TRUNC: 8 };

export class Exit extends Error {
  constructor(code) { super(`exit ${code}`); this.code = code; }
}

/** An in-memory file system. `files`: { "/main.cell": "text" | Uint8Array }. */
export class MemFS {
  constructor(files = {}) {
    this.nodes = new Map([["/", { dir: true, mtime: Date.now() }]]);
    this.ino = new Map();
    for (const [p, v] of Object.entries(files)) this.write(p, v);
  }
  static norm(path) {
    const out = [];
    for (const part of path.split("/")) {
      if (part === "" || part === ".") continue;
      if (part === "..") out.pop(); else out.push(part);
    }
    return "/" + out.join("/");
  }
  static parent(path) { return path.slice(0, path.lastIndexOf("/")) || "/"; }
  mkdirs(path) {
    if (path !== "/" && !this.nodes.has(path)) {
      this.mkdirs(MemFS.parent(path));
      this.nodes.set(path, { dir: true, mtime: Date.now() });
    }
  }
  write(path, value) {
    path = MemFS.norm(path);
    this.mkdirs(MemFS.parent(path));
    const data = typeof value === "string" ? new TextEncoder().encode(value) : value;
    this.nodes.set(path, { dir: false, data, size: data.length, mtime: Date.now() });
  }
  read(path) {
    const n = this.nodes.get(MemFS.norm(path));
    return n && !n.dir ? n.data.subarray(0, n.size) : undefined;
  }
  children(path) {
    const prefix = path === "/" ? "/" : path + "/";
    const names = [];
    for (const p of this.nodes.keys()) {
      if (p !== "/" && p.startsWith(prefix) && !p.slice(prefix.length).includes("/")) names.push(p.slice(prefix.length));
    }
    return names.sort();
  }
  /** Remove a path and everything under it. */
  remove(path) {
    path = MemFS.norm(path);
    for (const p of [...this.nodes.keys()]) if (p === path || p.startsWith(path + "/")) this.nodes.delete(p);
  }
  /** Back to an empty disk. */
  clear() {
    this.nodes = new Map([["/", { dir: true, mtime: Date.now() }]]);
  }
  inode(path) {
    if (!this.ino.has(path)) this.ino.set(path, BigInt(this.ino.size + 2));
    return this.ino.get(path);
  }
}

function resize(node, size) {
  if (size > node.data.length) {
    const grown = new Uint8Array(Math.max(size, node.data.length * 2, 256));
    grown.set(node.data.subarray(0, node.size));
    node.data = grown;
  } else if (size < node.size) {
    node.data.fill(0, size, node.size);
  }
  node.size = size;
}

/**
 * Run a compiled soma.wasm once. `out(fd, bytes)` receives stdout (1) and
 * stderr (2). Returns the exit code; a trap comes back as { trap: message }.
 */
export function run(module, { args, env = {}, fs, out, stdin = new Uint8Array(0) }) {
  let memory;
  let stdinAt = 0;
  const view = () => new DataView(memory.buffer);
  const bytes = () => new Uint8Array(memory.buffer);
  const text = (ptr, len) => new TextDecoder().decode(bytes().subarray(ptr, ptr + len));
  const enc = new TextEncoder();

  // fd 0-2: the standard streams; fd 3: the root directory, the one preopen
  const fds = [{ std: 0 }, { std: 1 }, { std: 2 }, { path: "/", dir: true }];
  const open = (entry) => {
    let i = fds.findIndex((f, n) => n > 3 && f === null);
    if (i < 0) i = fds.length;
    fds[i] = entry;
    return i;
  };
  const at = (fd, ptr, len) => {
    const base = fds[fd];
    if (!base || !base.dir) return null;
    const rel = text(ptr, len);
    return MemFS.norm(rel.startsWith("/") ? rel : base.path + "/" + rel);
  };
  const stat = (ptr, path, node) => {
    const v = view();
    const t = BigInt(Math.round(node.mtime ?? 0)) * 1000000n;
    v.setBigUint64(ptr, 1n, true);
    v.setBigUint64(ptr + 8, fs.inode(path), true);
    v.setUint8(ptr + 16, node.dir ? FT.DIR : FT.FILE);
    v.setBigUint64(ptr + 24, 1n, true);
    v.setBigUint64(ptr + 32, BigInt(node.dir ? 0 : node.size), true);
    v.setBigUint64(ptr + 40, t, true);
    v.setBigUint64(ptr + 48, t, true);
    v.setBigUint64(ptr + 56, t, true);
  };
  const strings = (list, countPtr, sizePtr) => {
    const v = view();
    v.setUint32(countPtr, list.length, true);
    v.setUint32(sizePtr, list.reduce((n, s) => n + enc.encode(s).length + 1, 0), true);
    return E.OK;
  };
  const putStrings = (list, ptrs, buf) => {
    for (const s of list) {
      const b = enc.encode(s);
      view().setUint32(ptrs, buf, true);
      bytes().set(b, buf);
      bytes()[buf + b.length] = 0;
      ptrs += 4;
      buf += b.length + 1;
    }
    return E.OK;
  };
  // (HOME: without one the binary panics — the standard library of this
  // target has no home directory to answer with)
  const envList = Object.entries({ HOME: "/", ...env }).map(([k, v]) => `${k}=${v}`);

  const wasi = {
    args_sizes_get: (c, s) => strings(args, c, s),
    args_get: (p, b) => putStrings(args, p, b),
    environ_sizes_get: (c, s) => strings(envList, c, s),
    environ_get: (p, b) => putStrings(envList, p, b),

    clock_time_get(id, _precision, ptr) {
      const ms = id === 0 ? Date.now() : performance.now();
      view().setBigUint64(ptr, BigInt(Math.round(ms * 1e6)), true);
      return E.OK;
    },
    random_get(ptr, len) {
      for (let done = 0; done < len; done += 65536) {
        const chunk = new Uint8Array(Math.min(65536, len - done));
        crypto.getRandomValues(chunk);
        bytes().set(chunk, ptr + done);
      }
      return E.OK;
    },
    sched_yield: () => E.OK,
    proc_exit(code) { throw new Exit(code); },
    // a sleep: the only subscriptions this program makes are clocks
    poll_oneoff(inPtr, outPtr, n, countPtr) {
      const v = view();
      let wait = 0;
      for (let i = 0; i < n; i++) {
        const s = inPtr + 48 * i;
        if (v.getUint8(s + 8) === 0) {
          const t = Number(v.getBigUint64(s + 24, true)) / 1e6;
          const absolute = v.getUint16(s + 40, true) & 1;
          wait = Math.max(wait, absolute ? t - (v.getUint32(s + 16, true) === 0 ? Date.now() : performance.now()) : t);
        }
        v.setBigUint64(outPtr + 32 * i, v.getBigUint64(s, true), true);
        v.setUint16(outPtr + 32 * i + 8, 0, true);
        v.setUint8(outPtr + 32 * i + 10, v.getUint8(s + 8));
      }
      const until = performance.now() + Math.min(wait, 10000);
      while (performance.now() < until) { /* one thread: wait here */ }
      v.setUint32(countPtr, n, true);
      return E.OK;
    },

    fd_prestat_get(fd, ptr) {
      if (fd !== 3) return E.BADF;
      view().setUint8(ptr, 0);
      view().setUint32(ptr + 4, 1, true);
      return E.OK;
    },
    fd_prestat_dir_name(fd, ptr, len) {
      if (fd !== 3) return E.BADF;
      bytes().set(enc.encode("/").subarray(0, len), ptr);
      return E.OK;
    },
    fd_fdstat_get(fd, ptr) {
      const f = fds[fd];
      if (!f) return E.BADF;
      const v = view();
      v.setUint8(ptr, f.std !== undefined ? FT.CHAR : f.dir ? FT.DIR : FT.FILE);
      v.setUint16(ptr + 2, f.append ? 1 : 0, true);
      v.setBigUint64(ptr + 8, 0xffffffffffffffffn, true);
      v.setBigUint64(ptr + 16, 0xffffffffffffffffn, true);
      return E.OK;
    },
    fd_fdstat_set_flags: (fd) => (fds[fd] ? E.OK : E.BADF),
    fd_sync: (fd) => (fds[fd] ? E.OK : E.BADF),
    fd_close(fd) {
      if (!fds[fd] || fd < 4) return fds[fd] ? E.OK : E.BADF;
      fds[fd] = null;
      return E.OK;
    },
    fd_filestat_get(fd, ptr) {
      const f = fds[fd];
      if (!f) return E.BADF;
      if (f.std !== undefined) {
        bytes().fill(0, ptr, ptr + 64);
        view().setUint8(ptr + 16, FT.CHAR);
        return E.OK;
      }
      const node = fs.nodes.get(f.path);
      if (!node) return E.NOENT;
      stat(ptr, f.path, node);
      return E.OK;
    },
    fd_filestat_set_size(fd, size) {
      const f = fds[fd];
      if (!f || !f.node) return E.BADF;
      resize(f.node, Number(size));
      return E.OK;
    },
    fd_seek(fd, offset, whence, ptr) {
      const f = fds[fd];
      if (!f) return E.BADF;
      if (!f.node) return f.std !== undefined ? 70 /* ESPIPE */ : E.ISDIR;
      const from = whence === 0 ? 0 : whence === 1 ? f.pos : f.node.size;
      const pos = from + Number(offset);
      if (pos < 0) return E.INVAL;
      f.pos = pos;
      view().setBigUint64(ptr, BigInt(pos), true);
      return E.OK;
    },
    fd_read(fd, iovs, n, donePtr) {
      const f = fds[fd];
      if (!f) return E.BADF;
      if (f.dir) return E.ISDIR;
      let done = 0;
      for (let i = 0; i < n; i++) {
        const ptr = view().getUint32(iovs + 8 * i, true);
        const len = view().getUint32(iovs + 8 * i + 4, true);
        let chunk;
        if (f.std === 0) {
          chunk = stdin.subarray(stdinAt, stdinAt + len);
          stdinAt += chunk.length;
        } else if (f.node) {
          chunk = f.node.data.subarray(Math.min(f.pos, f.node.size), Math.min(f.pos + len, f.node.size));
          f.pos += chunk.length;
        } else return E.BADF;
        bytes().set(chunk, ptr);
        done += chunk.length;
        if (chunk.length < len) break;
      }
      view().setUint32(donePtr, done, true);
      return E.OK;
    },
    fd_write(fd, iovs, n, donePtr) {
      const f = fds[fd];
      if (!f) return E.BADF;
      if (f.dir) return E.ISDIR;
      let done = 0;
      for (let i = 0; i < n; i++) {
        const ptr = view().getUint32(iovs + 8 * i, true);
        const len = view().getUint32(iovs + 8 * i + 4, true);
        const chunk = bytes().slice(ptr, ptr + len);
        if (f.std === 1 || f.std === 2) out(f.std, chunk);
        else if (f.node) {
          if (f.append) f.pos = f.node.size;
          if (f.pos + len > f.node.size) resize(f.node, f.pos + len);
          f.node.data.set(chunk, f.pos);
          f.pos += len;
          f.node.mtime = Date.now();
        } else return E.BADF;
        done += len;
      }
      view().setUint32(donePtr, done, true);
      return E.OK;
    },
    fd_readdir(fd, buf, len, cookie, usedPtr) {
      const f = fds[fd];
      if (!f || !f.dir) return E.BADF;
      const names = fs.children(f.path);
      let used = 0;
      for (let i = Number(cookie); i < names.length && used < len; i++) {
        const path = MemFS.norm(f.path + "/" + names[i]);
        const name = enc.encode(names[i]);
        const entry = new Uint8Array(24 + name.length);
        const v = new DataView(entry.buffer);
        v.setBigUint64(0, BigInt(i + 1), true);
        v.setBigUint64(8, fs.inode(path), true);
        v.setUint32(16, name.length, true);
        v.setUint8(20, fs.nodes.get(path).dir ? FT.DIR : FT.FILE);
        entry.set(name, 24);
        const part = entry.subarray(0, Math.min(entry.length, len - used));
        bytes().set(part, buf + used);
        used += part.length;
      }
      view().setUint32(usedPtr, used, true);
      return E.OK;
    },

    path_open(fd, _dirflags, pathPtr, pathLen, oflags, _rights, _inheriting, fdflags, fdPtr) {
      const path = at(fd, pathPtr, pathLen);
      if (path === null) return E.BADF;
      let node = fs.nodes.get(path);
      if (node && (oflags & O.CREAT) && (oflags & O.EXCL)) return E.EXIST;
      if (!node) {
        if (!(oflags & O.CREAT)) return E.NOENT;
        const parent = fs.nodes.get(MemFS.parent(path));
        if (!parent) return E.NOENT;
        if (!parent.dir) return E.NOTDIR;
        node = { dir: false, data: new Uint8Array(0), size: 0, mtime: Date.now() };
        fs.nodes.set(path, node);
      }
      if ((oflags & O.DIRECTORY) && !node.dir) return E.NOTDIR;
      if (node.dir) {
        view().setUint32(fdPtr, open({ path, dir: true }), true);
        return E.OK;
      }
      if (oflags & O.TRUNC) resize(node, 0);
      view().setUint32(fdPtr, open({ path, node, pos: 0, append: (fdflags & 1) !== 0 }), true);
      return E.OK;
    },
    path_filestat_get(fd, _flags, pathPtr, pathLen, ptr) {
      const path = at(fd, pathPtr, pathLen);
      if (path === null) return E.BADF;
      const node = fs.nodes.get(path);
      if (!node) return E.NOENT;
      stat(ptr, path, node);
      return E.OK;
    },
    path_filestat_set_times: () => E.OK,
    path_create_directory(fd, pathPtr, pathLen) {
      const path = at(fd, pathPtr, pathLen);
      if (path === null) return E.BADF;
      if (fs.nodes.has(path)) return E.EXIST;
      const parent = fs.nodes.get(MemFS.parent(path));
      if (!parent) return E.NOENT;
      if (!parent.dir) return E.NOTDIR;
      fs.nodes.set(path, { dir: true, mtime: Date.now() });
      return E.OK;
    },
    path_remove_directory(fd, pathPtr, pathLen) {
      const path = at(fd, pathPtr, pathLen);
      if (path === null) return E.BADF;
      const node = fs.nodes.get(path);
      if (!node) return E.NOENT;
      if (!node.dir) return E.NOTDIR;
      if (fs.children(path).length) return E.NOTEMPTY;
      fs.nodes.delete(path);
      return E.OK;
    },
    path_unlink_file(fd, pathPtr, pathLen) {
      const path = at(fd, pathPtr, pathLen);
      if (path === null) return E.BADF;
      const node = fs.nodes.get(path);
      if (!node) return E.NOENT;
      if (node.dir) return E.ISDIR;
      fs.nodes.delete(path);
      return E.OK;
    },
    path_rename(fd, oldPtr, oldLen, newFd, newPtr, newLen) {
      const from = at(fd, oldPtr, oldLen);
      const to = at(newFd, newPtr, newLen);
      if (from === null || to === null) return E.BADF;
      if (!fs.nodes.has(from)) return E.NOENT;
      if (!fs.nodes.has(MemFS.parent(to))) return E.NOENT;
      const target = fs.nodes.get(to);
      if (target && target.dir && fs.children(to).length) return E.NOTEMPTY;
      for (const p of [...fs.nodes.keys()]) {
        if (p === from || p.startsWith(from + "/")) {
          fs.nodes.set(to + p.slice(from.length), fs.nodes.get(p));
          fs.nodes.delete(p);
        }
      }
      return E.OK;
    },
    path_readlink: () => E.INVAL,
  };

  // The `[native]` handlers of the program, which the compiler hands over
  // as WebAssembly of their own (compiler/src/codegen/wasm_jit.rs): they are
  // instantiated here and the browser compiles them to machine code. A call
  // that traps is the compiled code saying "not for me": the interpreter
  // then runs the handler.
  const compiled = [];
  const host = {
    jit_load(ptr, len) {
      try {
        compiled.push(new WebAssembly.Instance(new WebAssembly.Module(bytes().slice(ptr, ptr + len))));
        return compiled.length - 1;
      } catch {
        return -1;
      }
    },
    jit_call(handle, namePtr, nameLen, argsPtr, count, resultPtr) {
      try {
        const args = [];
        for (let i = 0; i < count; i++) args.push(view().getBigInt64(argsPtr + 8 * i, true));
        const result = compiled[handle].exports[text(namePtr, nameLen)](...args);
        view().setBigInt64(resultPtr, result, true);
        return 0;
      } catch {
        return 1;
      }
    },
  };

  // anything else the binary may ask of WASI is answered "not here"
  const provided = { wasi_snapshot_preview1: new Proxy(wasi, { get: (t, k) => t[k] ?? (() => E.NOSYS) }), soma_host: host };
  const imports = {};
  for (const i of WebAssembly.Module.imports(module)) {
    if (!provided[i.module] || !provided[i.module][i.name]) throw new Error(`soma.wasm imports ${i.module}.${i.name}`);
    (imports[i.module] ??= {})[i.name] = provided[i.module][i.name];
  }
  const instance = new WebAssembly.Instance(module, imports);
  memory = instance.exports.memory;
  try {
    instance.exports._start();
    return { code: 0 };
  } catch (e) {
    if (e instanceof Exit) return { code: e.code };
    return { code: 134, trap: e instanceof RangeError ? "the call stack of the browser is exhausted (recursion too deep)" : String(e.message ?? e) };
  }
}
