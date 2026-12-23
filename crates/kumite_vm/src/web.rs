use super::{dispatch, range, Host, MAX_MEMORY, NO_FOLDER, OK, UNSUPPORTED};
use anyhow::{anyhow, Context, Result};
use js_sys::{Array, Function, Object, Reflect, Uint8Array, WebAssembly};
use std::{cell::RefCell, rc::Rc};
use wasm_bindgen::{prelude::*, JsCast};
use wasm_bindgen_futures::JsFuture;

struct State<H> {
    host: H,
    reply: Vec<u8>,
    ticks: u64,
    memory: Option<WebAssembly::Memory>,
}

impl<H> State<H> {
    /// The game's memory at `ptr`. (Made anew each time: the array dies when the memory grows.)
    fn view(&self, ptr: i32, len: usize) -> Result<Uint8Array, JsValue> {
        let all = Uint8Array::new(&self.memory.as_ref().ok_or("the game has no memory")?.buffer());
        // shortcut: a browser cannot limit another module's memory as it grows, so it is checked at the calls;
        // enough while a page's own limits stop the rest
        if all.length() as usize > MAX_MEMORY {
            return Err("the game takes too much memory".into());
        }
        let r = range(ptr, len, all.length() as usize).ok_or("the game named memory it does not have")?;
        Ok(all.subarray(r.start as u32, r.end as u32))
    }
}

pub struct Vm<H: Host> {
    state: Rc<RefCell<State<H>>>,
    exports: Object,
    // (the game's imports live as long as it)
    _imports: Vec<JsValue>,
}

fn error(e: JsValue) -> anyhow::Error {
    let text = e.dyn_ref::<js_sys::Error>().map(|e| String::from(e.message())).or_else(|| e.as_string());
    anyhow!(text.unwrap_or_else(|| format!("{e:?}")))
}

fn set(o: &Object, name: &str, f: &JsValue) -> Result<()> {
    Reflect::set(o, &name.into(), f).map(drop).map_err(error)
}

type F1 = dyn Fn(i32) -> Result<(), JsValue>;
type F2 = dyn Fn(i32, i32) -> Result<i32, JsValue>;
type Clock = dyn Fn(i32, JsValue, i32) -> Result<i32, JsValue>;

impl<H: Host> Vm<H> {
    pub async fn new(logic: &[u8], host: H) -> Result<Self> {
        let state = Rc::new(RefCell::new(State { host, reply: Vec::new(), ticks: 0, memory: None }));
        // (a big module may only be compiled off the page's thread)
        let module: WebAssembly::Module = JsFuture::from(WebAssembly::compile(&Uint8Array::from(logic))).await.map_err(error)?.unchecked_into();
        let mut keep = Vec::new();
        let (kumite, wasi) = (Object::new(), Object::new());

        let s = state.clone();
        let call = Closure::<F2>::new(move |ptr, len| {
            let s = &mut *s.try_borrow_mut().map_err(|_| "a call inside a call")?;
            let bytes = s.view(ptr, len as u32 as usize)?.to_vec();
            Ok(dispatch(&mut s.host, &bytes, &mut s.reply))
        });
        let s = state.clone();
        let reply = Closure::<F1>::new(move |ptr| {
            let mut s = s.borrow_mut();
            let r = std::mem::take(&mut s.reply);
            s.view(ptr, r.len())?.copy_from(&r);
            Ok(())
        });
        set(&kumite, "call", call.as_ref())?;
        set(&kumite, "reply", reply.as_ref())?;
        keep.extend([call.into_js_value(), reply.into_js_value()]);

        // every WASI call refuses, but the few below
        let refuse = Function::new_no_args(&format!("return {UNSUPPORTED}"));
        for i in WebAssembly::Module::imports(&module).iter() {
            let field = |k: &str| Reflect::get(&i, &k.into()).ok().and_then(|v| v.as_string());
            if field("module").as_deref() == Some("wasi_snapshot_preview1")
                && let Some(name) = field("name")
            {
                set(&wasi, &name, &refuse)?;
            }
        }
        let s = state.clone();
        let clock = Closure::<Clock>::new(move |_, _, at| {
            let s = s.borrow();
            s.view(at, 8)?.copy_from(&super::clock(s.ticks).to_le_bytes());
            Ok(OK)
        });
        let s = state.clone();
        let random = Closure::<F2>::new(move |at, len| {
            let v = s.borrow().view(at, len as u32 as usize)?;
            v.fill(0x5a, 0, v.length());
            Ok(OK)
        });
        let s = state.clone();
        let sizes = Closure::<F2>::new(move |a, b| {
            for at in [a, b] {
                s.borrow().view(at, 4)?.fill(0, 0, 4);
            }
            Ok(OK)
        });
        let exit = Closure::<F1>::new(|code| Err(format!("the game stopped itself ({code})").into()));
        let ok = Function::new_no_args("return 0");
        let no_folder = Function::new_no_args(&format!("return {NO_FOLDER}"));
        for (name, f) in [
            ("clock_time_get", clock.as_ref()),
            ("random_get", random.as_ref()),
            ("environ_sizes_get", sizes.as_ref()),
            ("args_sizes_get", sizes.as_ref()),
            ("environ_get", ok.as_ref()),
            ("args_get", ok.as_ref()),
            ("fd_prestat_get", no_folder.as_ref()),
            ("proc_exit", exit.as_ref()),
        ] {
            set(&wasi, name, f)?;
        }
        keep.extend([clock.into_js_value(), random.into_js_value(), sizes.into_js_value(), exit.into_js_value()]);

        let imports = Object::new();
        set(&imports, "kumite", &kumite)?;
        set(&imports, "wasi_snapshot_preview1", &wasi)?;
        let instance = JsFuture::from(WebAssembly::instantiate_module(&module, &imports)).await.map_err(error)?;
        let exports: Object = Reflect::get(&instance, &"exports".into()).map_err(error)?.unchecked_into();
        state.borrow_mut().memory = Reflect::get(&exports, &"memory".into()).ok().and_then(|m| m.dyn_into().ok());
        let vm = Self { state, exports, _imports: keep };
        if vm.export("_initialize").is_ok() {
            vm.run("_initialize", None)?;
        }
        Ok(vm)
    }

    fn export(&self, name: &str) -> Result<Function> {
        Reflect::get(&self.exports, &name.into()).ok().and_then(|f| f.dyn_into().ok()).with_context(|| format!("the game has no {name}"))
    }

    pub fn api(&self) -> Result<u32> {
        let v = self.export("kumite_api")?.call0(&JsValue::NULL).map_err(error)?;
        v.as_f64().map(|v| v as u32).context("the game has no version")
    }

    pub fn run(&self, name: &str, size: Option<[f32; 2]>) -> Result<()> {
        let args: Array = size.iter().flatten().map(|v| JsValue::from(*v)).collect();
        self.export(name)?.apply(&JsValue::NULL, &args).map(drop).map_err(error)
    }

    pub fn ticked(&self) {
        self.state.borrow_mut().ticks += 1;
    }

    pub fn host<R>(&self, f: impl FnOnce(&mut H) -> R) -> R {
        f(&mut self.state.borrow_mut().host)
    }
}
