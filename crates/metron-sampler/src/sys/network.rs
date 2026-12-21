//! Bytes per network connection, from Apple's private `NetworkStatistics`
//! library (what `nettop` and Activity Monitor use). It shows this user's
//! connections without root.
//!
//! The library is opened at run time, so Metron still starts if it goes
//! away. It reports through C *blocks* on a queue of its own; the handlers
//! here only note each connection's process and byte counts. Addresses and
//! ports are part of what macOS hands over, but never looked at.

use std::collections::HashMap;
use std::ffi::{CStr, c_char, c_int, c_ulong, c_void};
use std::mem::transmute;
use std::ptr;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

use core_foundation::base::{CFAllocatorRef, TCFType};
use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
use core_foundation::string::{CFString, CFStringRef};

use super::iokit::{flag, number};
use super::time::Timebase;
use crate::raw::RawClient;
use crate::usage::UsageSource;

const LIBRARY: &CStr =
    c"/System/Library/PrivateFrameworks/NetworkStatistics.framework/NetworkStatistics";

/// A reading normally takes under a millisecond.
const PATIENCE: Duration = Duration::from_secs(1);

type Manager = *mut c_void;
type Source = *mut c_void;
type Queue = *mut c_void;

unsafe extern "C" {
    // <dispatch/queue.h>, part of libSystem.
    fn dispatch_queue_create(label: *const c_char, attributes: *const c_void) -> Queue;
    fn dispatch_release(object: Queue);
    // <Block.h>
    static _NSConcreteStackBlock: [*const c_void; 32];
}

/// The library's functions and dictionary keys.
struct Library {
    create: Create,
    destroy: Destroy,
    add_tcp: Add,
    add_udp: Add,
    query_descriptions: Query,
    query_counts: Query,
    on_removed: SetHandler,
    on_counts: SetHandler,
    on_description: SetHandler,
    keys: Keys,
}

type Create = unsafe extern "C" fn(CFAllocatorRef, Queue, *const Block) -> Manager;
type Destroy = unsafe extern "C" fn(Manager);
type Add = unsafe extern "C" fn(Manager) -> c_int;
type Query = unsafe extern "C" fn(Manager, *const Block);
type SetHandler = unsafe extern "C" fn(Source, *const Block);

struct Keys {
    pid: CFString,
    received: CFString,
    sent: CFString,
    opened: CFString,
    loopback: CFString,
}

// SAFETY: function pointers and immutable constant strings of the library.
unsafe impl Send for Library {}
// SAFETY: as above; nothing in it ever changes.
unsafe impl Sync for Library {}

impl Library {
    fn open() -> Result<Self, String> {
        // SAFETY: a NUL-terminated path. The library stays open for good.
        let handle = unsafe { libc::dlopen(LIBRARY.as_ptr(), libc::RTLD_LAZY) };
        if handle.is_null() {
            return Err("macOS's network statistics library is missing".into());
        }
        let symbol = |name: &CStr| {
            // SAFETY: an open handle and a NUL-terminated name.
            let symbol = unsafe { libc::dlsym(handle, name.as_ptr()) };
            if symbol.is_null() {
                Err(format!("macOS's network statistics have no {name:?}"))
            } else {
                Ok(symbol)
            }
        };
        let key = |name| {
            // SAFETY: the symbol is a constant CFStringRef that is never freed.
            Ok::<_, String>(unsafe {
                CFString::wrap_under_get_rule(*symbol(name)?.cast::<CFStringRef>())
            })
        };
        // SAFETY: the library's functions of these names have these types.
        unsafe {
            Ok(Self {
                create: transmute::<*mut c_void, Create>(symbol(c"NStatManagerCreate")?),
                destroy: transmute::<*mut c_void, Destroy>(symbol(c"NStatManagerDestroy")?),
                add_tcp: transmute::<*mut c_void, Add>(symbol(c"NStatManagerAddAllTCP")?),
                add_udp: transmute::<*mut c_void, Add>(symbol(c"NStatManagerAddAllUDP")?),
                query_descriptions: transmute::<*mut c_void, Query>(symbol(
                    c"NStatManagerQueryAllSourcesDescriptions",
                )?),
                query_counts: transmute::<*mut c_void, Query>(symbol(
                    c"NStatManagerQueryAllSources",
                )?),
                on_removed: transmute::<*mut c_void, SetHandler>(symbol(
                    c"NStatSourceSetRemovedBlock",
                )?),
                on_counts: transmute::<*mut c_void, SetHandler>(symbol(
                    c"NStatSourceSetCountsBlock",
                )?),
                on_description: transmute::<*mut c_void, SetHandler>(symbol(
                    c"NStatSourceSetDescriptionBlock",
                )?),
                keys: Keys {
                    pid: key(c"kNStatSrcKeyPID")?,
                    received: key(c"kNStatSrcKeyRxBytes")?,
                    sent: key(c"kNStatSrcKeyTxBytes")?,
                    opened: key(c"kNStatSrcKeyStartAbsoluteTime")?,
                    loopback: key(c"kNStatSrcKeyInterfaceTypeLoopback")?,
                },
            })
        }
    }
}

/// What the handlers write and [`Connections::read`] reads.
struct Shared {
    library: Library,
    timebase: Timebase,
    state: Mutex<State>,
    answered: Condvar,
}

#[derive(Default)]
struct State {
    next_id: u64,
    open: HashMap<u64, Connection>,
    /// Closed since the last reading, with their final counts.
    closed: Vec<RawClient>,
    /// The last question that was answered.
    answer: u64,
}

#[derive(Default)]
struct Connection {
    pid: Option<i32>,
    used: [u64; 2],
    opened_ns: Option<u64>,
    /// Between two programs on this Mac.
    loopback: bool,
}

impl Connection {
    fn client(&self, id: u64) -> Option<RawClient> {
        Some(RawClient {
            id,
            pid: self.pid.filter(|_| !self.loopback)?,
            used: self.used,
            opened_ns: self.opened_ns,
        })
    }
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn update(&self, id: u64, about: &CFDictionary) {
        let keys = &self.library.keys;
        let count = |key| number(about, key).and_then(|n| u64::try_from(n).ok());
        let mut state = self.state();
        let Some(c) = state.open.get_mut(&id) else {
            return;
        };
        if let Some(pid) = number(about, &keys.pid) {
            c.pid = i32::try_from(pid).ok();
            c.opened_ns = count(&keys.opened).map(|t| self.timebase.to_ns(t));
        }
        c.loopback |= flag(about, &keys.loopback);
        for (used, key) in c.used.iter_mut().zip([&keys.received, &keys.sent]) {
            *used = count(key).unwrap_or(*used).max(*used);
        }
    }
}

/// Every connection of this user's processes.
struct Connections {
    manager: Manager,
    queue: Queue,
    shared: Arc<Shared>,
    asked: u64,
}

// SAFETY: the library does its work on the queue it was given and accepts
// calls from any thread; `Connections` makes them one at a time.
unsafe impl Send for Connections {}

impl Connections {
    fn open() -> Result<Self, String> {
        let shared = Arc::new(Shared {
            library: Library::open()?,
            timebase: Timebase::read(),
            state: Mutex::default(),
            answered: Condvar::new(),
        });
        // SAFETY: a NUL-terminated label and the default attributes.
        let queue = unsafe { dispatch_queue_create(c"metron-network".as_ptr(), ptr::null()) };
        let added = StackBlock::new(&shared, 0, on_added as *const c_void);
        // SAFETY: a live queue; the library copies the block.
        let manager = unsafe { (shared.library.create)(ptr::null(), queue, &raw const *added) };
        if manager.is_null() {
            // SAFETY: created above and not used by anything else.
            unsafe { dispatch_release(queue) };
            return Err("macOS refused its network statistics".into());
        }
        // SAFETY: a live manager.
        unsafe {
            (shared.library.add_tcp)(manager);
            (shared.library.add_udp)(manager);
        }
        Ok(Self {
            manager,
            queue,
            shared,
            asked: 0,
        })
    }

    fn read(&mut self) -> Result<Vec<RawClient>, String> {
        // Whose they are, then how much: descriptions repeat old counts.
        drop(self.ask(self.shared.library.query_descriptions)?);
        let mut state = self.ask(self.shared.library.query_counts)?;
        let mut clients = std::mem::take(&mut state.closed);
        clients.extend(state.open.iter().filter_map(|(&id, c)| c.client(id)));
        Ok(clients)
    }

    /// Returns once every connection has answered.
    fn ask(&mut self, query: Query) -> Result<MutexGuard<'_, State>, String> {
        self.asked += 1;
        let asked = self.asked;
        let answered = StackBlock::new(&self.shared, asked, on_answered as *const c_void);
        // SAFETY: a live manager; the library copies the block.
        unsafe { query(self.manager, &raw const *answered) };
        let (state, waited) = self
            .shared
            .answered
            .wait_timeout_while(self.shared.state(), PATIENCE, |s| s.answer < asked)
            .unwrap_or_else(|e| e.into_inner());
        if waited.timed_out() {
            return Err("macOS's network statistics don't answer".into());
        }
        Ok(state)
    }
}

impl Drop for Connections {
    fn drop(&mut self) {
        // SAFETY: both are ours and not used afterwards. Handlers that still
        // run hold their own reference to `shared`.
        unsafe {
            (self.shared.library.destroy)(self.manager);
            dispatch_release(self.queue);
        }
    }
}

/// [`Connections`], opened when first read and again after a failure.
#[derive(Default)]
pub(crate) struct NetworkClients(Option<Connections>);

impl UsageSource for NetworkClients {
    fn read(&mut self) -> Result<Vec<RawClient>, String> {
        let connections = match &mut self.0 {
            Some(connections) => connections,
            none => none.insert(Connections::open()?),
        };
        let clients = connections.read();
        if clients.is_err() {
            self.0 = None;
        }
        clients
    }
}

// MARK: Handlers, all called on the queue

/// `void (^)(NStatSourceRef, void *)`
unsafe extern "C" fn on_added(block: *const Block, source: Source, _: *mut c_void) {
    // SAFETY: the library passes the block it copied, alive for the call.
    let shared = unsafe { (*block).shared() };
    let id = {
        let mut state = shared.state();
        state.next_id += 1;
        let id = state.next_id;
        state.open.insert(id, Connection::default());
        id
    };
    let library = &shared.library;
    let about = StackBlock::new(&shared, id, on_about as *const c_void);
    let removed = StackBlock::new(&shared, id, on_removed as *const c_void);
    // SAFETY: a live source; the library copies the blocks.
    unsafe {
        (library.on_description)(source, &raw const *about);
        (library.on_counts)(source, &raw const *about);
        (library.on_removed)(source, &raw const *removed);
    }
}

/// `void (^)(CFDictionaryRef)`
unsafe extern "C" fn on_about(block: *const Block, about: CFDictionaryRef) {
    if about.is_null() {
        return;
    }
    // SAFETY: the block as above, and a dictionary alive for the call.
    unsafe {
        let about = CFDictionary::wrap_under_get_rule(about);
        (*block).shared().update((*block).id, &about);
    }
}

/// `void (^)(void)`, after the final counts.
unsafe extern "C" fn on_removed(block: *const Block) {
    // SAFETY: as in `on_added`.
    let (shared, id) = unsafe { ((*block).shared(), (*block).id) };
    let mut state = shared.state();
    if let Some(c) = state.open.remove(&id) {
        state.closed.extend(c.client(id));
    }
}

/// `void (^)(void)`, after every source was asked.
unsafe extern "C" fn on_answered(block: *const Block) {
    // SAFETY: as in `on_added`.
    let (shared, id) = unsafe { ((*block).shared(), (*block).id) };
    shared.state().answer = id;
    shared.answered.notify_all();
}

// MARK: Blocks

/// A C block with what every handler here needs (the layout is Clang's
/// "Block Implementation Specification"). It starts on the stack; whoever
/// keeps it copies it, which calls `copy` below.
#[repr(C)]
struct Block {
    isa: *const c_void,
    flags: c_int,
    reserved: c_int,
    invoke: *const c_void,
    descriptor: *const Descriptor,
    shared: *const Shared,
    id: u64,
}

#[repr(C)]
struct Descriptor {
    reserved: c_ulong,
    size: c_ulong,
    copy: unsafe extern "C" fn(*mut Block, *const Block),
    dispose: unsafe extern "C" fn(*const Block),
}

static DESCRIPTOR: Descriptor = Descriptor {
    reserved: 0,
    size: size_of::<Block>() as c_ulong,
    copy,
    dispose,
};

const BLOCK_HAS_COPY_DISPOSE: c_int = 1 << 25;

/// A block that is still on the stack, together with what it points to.
struct StackBlock<'a> {
    block: Block,
    _shared: &'a Arc<Shared>,
}

impl std::ops::Deref for StackBlock<'_> {
    type Target = Block;
    fn deref(&self) -> &Block {
        &self.block
    }
}

impl<'a> StackBlock<'a> {
    fn new(shared: &'a Arc<Shared>, id: u64, invoke: *const c_void) -> Self {
        Self {
            block: Block {
                isa: (&raw const _NSConcreteStackBlock).cast(),
                flags: BLOCK_HAS_COPY_DISPOSE,
                reserved: 0,
                invoke,
                descriptor: &raw const DESCRIPTOR,
                shared: Arc::as_ptr(shared),
                id,
            },
            _shared: shared,
        }
    }
}

impl Block {
    fn shared(&self) -> Arc<Shared> {
        // SAFETY: the pointer came from an `Arc` and the copied block owns a
        // reference; this adds one for the caller.
        unsafe {
            Arc::increment_strong_count(self.shared);
            Arc::from_raw(self.shared)
        }
    }
}

unsafe extern "C" fn copy(_: *mut Block, from: *const Block) {
    // SAFETY: `shared` came from an `Arc` that is alive while copying. The
    // copy already has the same pointer; it now owns a reference.
    unsafe { Arc::increment_strong_count((*from).shared) };
}

unsafe extern "C" fn dispose(block: *const Block) {
    // SAFETY: only copies are disposed of, and each owns one reference.
    unsafe { Arc::decrement_strong_count((*block).shared) };
}
