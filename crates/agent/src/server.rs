use crate::frame::{
    FromAgent, Json, PROTOCOL, ToAgent, invalid, read_frame, read_into, write_response,
};
use git_engine::NetworkStop;
use parking_lot::Mutex;
use serde_json::Value;
use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::Duration;

#[derive(Clone)]
struct Outbox {
    writer: Arc<Mutex<dyn Write + Send>>,
    parts: bool,
}

struct Asks {
    next: AtomicU64,
    waiting: Mutex<Option<HashMap<u64, mpsc::Sender<Value>>>>,
}

impl Asks {
    fn remove(&self, id: u64) -> Option<mpsc::Sender<Value>> {
        self.waiting.lock().as_mut()?.remove(&id)
    }
}

#[derive(Clone)]
pub struct Events(Outbox, Arc<Asks>);

impl std::fmt::Debug for Events {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Events")
    }
}

impl Events {
    pub fn send(&self, event: Value) -> bool {
        send(&self.0, &FromAgent::Event { event })
            .inspect_err(|err| tracing::error!(error = ?err, context = "agent event"))
            .is_ok()
    }

    #[must_use]
    pub fn ask(&self, question: Value) -> Option<Value> {
        let (_, answered) = self.start_ask(question)?;
        answered.recv().ok()
    }

    #[must_use]
    pub fn ask_until(&self, question: Value, gone: &dyn Fn() -> bool) -> Option<Value> {
        if gone() {
            return None;
        }
        let (id, answered) = self.start_ask(question)?;
        while !gone() {
            match answered.recv_timeout(Duration::from_millis(100)) {
                Ok(answer) => return Some(answer),
                Err(mpsc::RecvTimeoutError::Disconnected) => return None,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
        self.1.remove(id);
        if let Err(err) = send(&self.0, &FromAgent::WithdrawAsk { id }) {
            tracing::error!(error = ?err, id, context = "withdrawing an agent question");
        }
        None
    }

    fn start_ask(&self, question: Value) -> Option<(u64, mpsc::Receiver<Value>)> {
        let id = self.1.next.fetch_add(1, Ordering::Relaxed);
        let (answer, answered) = mpsc::channel();
        self.1.waiting.lock().as_mut()?.insert(id, answer);
        if let Err(err) = send(&self.0, &FromAgent::Ask { id, question }) {
            tracing::error!(error = ?err, id, context = "agent ask");
            self.1.remove(id);
            return None;
        }
        Some((id, answered))
    }
}

#[derive(Debug)]
pub struct Call {
    id: u64,
    stop: NetworkStop,
    outbox: Events,
    delivery: std::sync::OnceLock<String>,
}

impl Call {
    #[must_use]
    pub fn stop(&self) -> &NetworkStop {
        &self.stop
    }

    pub fn required_chunk(&self, data: Json) -> bool {
        if let Err(err) = send(&self.outbox.0, &FromAgent::Chunk { id: self.id, data }) {
            self.delivery.get_or_init(|| err.to_string());
            return false;
        }
        true
    }

    pub fn chunk(&self, data: Json) -> bool {
        send(&self.outbox.0, &FromAgent::Chunk { id: self.id, data })
            .inspect_err(|err| tracing::error!(error = ?err, id = self.id, context = "agent chunk"))
            .is_ok()
    }
}

pub(crate) const PANIC_REPLY: &str = r#"{"kind":"unavailable","data":"An agent task panicked. The outcome is uncertain. Refresh and check repository state before retrying."}"#;

pub fn serve<R, W, S, H>(mut input: R, output: W, on_start: S, handler: H) -> io::Result<()>
where
    R: Read,
    W: Write + Send + 'static,
    S: FnOnce(Events),
    H: Fn(Value, &Call) -> Result<Json, Json> + Sync,
{
    let Some(crate::frame::Greeting {
        hello: ToAgent::Hello { protocol, version },
        parts,
    }) = read_frame(&mut input)?
    else {
        return Err(invalid("the first frame is not a hello"));
    };
    let outbox = Outbox {
        writer: Arc::new(Mutex::new(output)),
        parts,
    };
    send(
        &outbox,
        &FromAgent::Welcome {
            protocol: PROTOCOL,
            version: crate::VERSION.to_owned(),
        },
    )?;
    if protocol != PROTOCOL {
        tracing::error!(protocol, version, "a client of another protocol");
        return Ok(());
    }
    tracing::info!(version, "client connected");
    let asks = Arc::new(Asks {
        next: AtomicU64::default(),
        waiting: Mutex::new(Some(HashMap::new())),
    });
    on_start(Events(outbox.clone(), asks.clone()));
    let retired = AtomicBool::new(false);
    let running: Mutex<HashMap<u64, NetworkStop>> = Mutex::default();
    let (dispatch, ready) = mpsc::sync_channel::<(Value, Call)>(0);
    let ready = Mutex::new(ready);
    std::thread::scope(|scope| {
        let read = read_calls(
            &mut input,
            |id, request, stopped| {
                let stop = NetworkStop::default();
                if stopped {
                    stop.stop();
                }
                let call = Call {
                    id,
                    stop,
                    outbox: Events(outbox.clone(), asks.clone()),
                    delivery: std::sync::OnceLock::new(),
                };
                running.lock().insert(id, call.stop.clone());
                let job = match dispatch.try_send((request, call)) {
                    Ok(()) => return,
                    Err(mpsc::TrySendError::Full(job) | mpsc::TrySendError::Disconnected(job)) => {
                        job
                    }
                };
                let (running, handler, ready, retired) = (&running, &handler, &ready, &retired);
                scope.spawn(move || {
                    let mut next = Some(job);
                    while let Some((request, call)) = next {
                        let id = call.id;
                        let handled = if retired.load(Ordering::Acquire) {
                            None
                        } else {
                            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                handler(request, &call)
                            }))
                            .ok()
                        };
                        let outcome = handled.unwrap_or_else(|| {
                            retired.store(true, Ordering::Release);
                            tracing::error!(id, "agent worker failed, retiring session");
                            for stop in running.lock().values() {
                                stop.stop();
                            }
                            Err(serde_json::from_str(PANIC_REPLY)
                                .unwrap_or_else(|_| serde_json::value::RawValue::NULL.to_owned()))
                        });
                        let outcome = match (outcome, call.delivery.get()) {
                            (Ok(_), Some(reason)) => Err(serde_json::value::to_raw_value(
                                &git_engine::GitError::Unavailable(format!(
                                    "Agent stream interrupted: {reason}"
                                )),
                            )
                            .unwrap_or_else(|_| serde_json::value::RawValue::NULL.to_owned())),
                            (outcome, _) => outcome,
                        };
                        running.lock().remove(&id);
                        if let Err(err) = send(&call.outbox.0, &FromAgent::Reply { id, outcome }) {
                            tracing::error!(error = ?err, id, context = "agent reply");
                            break;
                        }
                        drop(call);
                        next = ready
                            .try_lock()
                            .and_then(|rx| rx.recv_timeout(Duration::from_secs(1)).ok());
                    }
                });
            },
            |id| {
                if let Some(stop) = running.lock().get(&id) {
                    stop.stop();
                }
            },
            |id, answer| {
                if let Some(waiting) = asks.remove(id) {
                    waiting.send(answer).ok();
                }
            },
        );
        drop(dispatch);
        asks.waiting.lock().take();
        for stop in running.lock().values() {
            stop.stop();
        }
        read
    })
}

fn read_calls<R: Read>(
    input: &mut R,
    mut call: impl FnMut(u64, Value, bool),
    cancel: impl Fn(u64),
    answer: impl Fn(u64, Value),
) -> io::Result<()> {
    let mut scratch = Vec::new();
    while let Some(frame) = read_into(input, &mut scratch, false)? {
        match frame {
            ToAgent::Call {
                id,
                request,
                stopped,
            } => call(id, request, stopped),
            ToAgent::Cancel { id } => cancel(id),
            ToAgent::Answer { id, answer: value } => answer(id, value),
            ToAgent::Hello { .. } => return Err(invalid("a second hello")),
        }
    }
    Ok(())
}

fn send(output: &Outbox, frame: &FromAgent) -> io::Result<()> {
    write_response(&mut *output.writer.lock(), frame, output.parts)
}
