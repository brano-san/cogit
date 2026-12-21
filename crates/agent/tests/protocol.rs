#![allow(clippy::unwrap_used)]

use agent::{
    AgentError, Call, Client, FromAgent, Json, PROTOCOL, ToAgent, read_frame, serve, write_frame,
};
use git_engine::NetworkStop;
use serde_json::{Value, json};
use std::io::{self, PipeReader, PipeWriter};
use std::sync::{Arc, Barrier, mpsc};
use std::thread::{self, JoinHandle};

type Handler = Box<dyn Fn(Value, &Call) -> Result<Value, Value> + Send + Sync>;

fn raw(value: Value) -> Json {
    serde_json::value::to_raw_value(&value).unwrap()
}

fn plain(outcome: Result<Json, Json>) -> Result<Value, Value> {
    let value = |json: Json| serde_json::from_str::<Value>(json.get()).unwrap();
    outcome.map(value).map_err(value)
}

fn values(
    handler: impl Fn(Value, &Call) -> Result<Value, Value> + Sync,
) -> impl Fn(Value, &Call) -> Result<Json, Json> + Sync {
    move |request, call| handler(request, call).map(raw).map_err(raw)
}

struct Wires {
    agent_in: PipeReader,
    agent_out: PipeWriter,
    client_in: PipeReader,
    client_out: PipeWriter,
}

fn wires() -> Wires {
    let (agent_in, client_out) = io::pipe().unwrap();
    let (client_in, agent_out) = io::pipe().unwrap();
    Wires {
        agent_in,
        agent_out,
        client_in,
        client_out,
    }
}

fn pair(handler: Handler) -> (Client, JoinHandle<io::Result<()>>) {
    let wires = wires();
    let server =
        thread::spawn(move || serve(wires.agent_in, wires.agent_out, |_| {}, values(handler)));
    let client = Client::connect(wires.client_in, wires.client_out).unwrap();
    (client, server)
}

#[test]
fn the_handshake_names_the_agent_version() {
    let (client, _server) = pair(Box::new(|request, _| Ok(request)));
    assert_eq!(client.version(), env!("CARGO_PKG_VERSION"));
}

#[test]
fn a_withdrawn_question_round_trips_with_its_id() {
    let frame = FromAgent::WithdrawAsk { id: 42 };
    assert_eq!(
        serde_json::to_value(&frame).unwrap(),
        json!({ "frame": "withdrawAsk", "body": { "id": 42 } })
    );
    let mut bytes = Vec::new();
    write_frame(&mut bytes, &frame).unwrap();
    let read: Option<FromAgent> = read_frame(&mut bytes.as_slice()).unwrap();
    assert!(matches!(read, Some(FromAgent::WithdrawAsk { id: 42 })));
}

#[test]
fn serializing_one_request_does_not_block_another_call() {
    struct Paused(mpsc::Sender<()>, mpsc::Receiver<()>);
    impl serde::Serialize for Paused {
        fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            self.0.send(()).unwrap();
            self.1.recv().unwrap();
            serializer.serialize_str("first")
        }
    }

    let (client, server) = pair(Box::new(|request, _| Ok(request)));
    let (started, ready) = mpsc::channel();
    let (resume, wait) = mpsc::channel();
    let (done, response) = mpsc::channel();
    thread::scope(|scope| {
        let client = &client;
        scope.spawn(move || {
            let first = client
                .call_streaming(Paused(started, wait), &|| false, &mut |_| {})
                .unwrap();
            assert_eq!(plain(first), Ok(json!("first")));
        });
        ready.recv().unwrap();
        scope.spawn(|| {
            let second = client.call(json!("second"), None).unwrap();
            let _ = done.send(plain(second));
        });
        let second = response.recv_timeout(std::time::Duration::from_secs(3));
        resume.send(()).unwrap();
        assert_eq!(second, Ok(Ok(json!("second"))));
    });
    drop(client);
    server.join().unwrap().unwrap();
}

#[test]
#[ignore]
fn sequential_calls_report_worker_count_and_elapsed_time() {
    use std::io::Write;
    let (client, server) = pair(Box::new(|_, _| {
        Ok(json!(format!("{:?}", thread::current().id())))
    }));
    let mut workers = std::collections::HashSet::new();
    let start = std::time::Instant::now();
    for _ in 0..100 {
        workers.insert(plain(client.call(Value::Null, None).unwrap()).unwrap());
    }
    writeln!(
        io::stdout(),
        "{} workers, {:?}",
        workers.len(),
        start.elapsed()
    )
    .unwrap();
    drop(client);
    server.join().unwrap().unwrap();
}

#[test]
fn ten_parallel_calls_get_their_own_answers() {
    let all_in = Arc::new(Barrier::new(10));
    let (client, _server) = pair(Box::new(move |request, _| {
        all_in.wait();
        Ok(json!({ "echo": request }))
    }));
    let client = Arc::new(client);
    let callers: Vec<_> = (0..10)
        .map(|n| {
            let client = client.clone();
            thread::spawn(move || (n, client.call(json!(n), None)))
        })
        .collect();
    for caller in callers {
        let (n, answer) = caller.join().unwrap();
        assert_eq!(plain(answer.unwrap()), Ok(json!({ "echo": n })));
    }
}

#[test]
fn an_error_of_the_handler_comes_back_as_an_error() {
    let (client, _server) = pair(Box::new(|_, _| Err(json!("no such repository"))));
    assert_eq!(
        plain(client.call(json!("open"), None).unwrap()),
        Err(json!("no such repository"))
    );
}

#[test]
fn a_cancel_reaches_the_running_call() {
    let (started_tx, started) = mpsc::channel();
    let started_tx = parking_lot::Mutex::new(started_tx);
    let (client, _server) = pair(Box::new(move |_, call: &Call| {
        started_tx.lock().send(()).unwrap();
        while !call.stop().is_stopped() {
            thread::yield_now();
        }
        Err(json!("canceled"))
    }));
    let stop = NetworkStop::default();
    let asker = stop.clone();
    thread::spawn(move || {
        started.recv().unwrap();
        asker.stop();
    });
    assert_eq!(
        plain(client.call(json!("fetch"), Some(&stop)).unwrap()),
        Err(json!("canceled"))
    );
}

#[test]
fn closing_the_pipe_stops_the_running_calls_and_ends_the_agent() {
    let wires = wires();
    let (started_tx, started) = mpsc::channel();
    let started_tx = parking_lot::Mutex::new(started_tx);
    let server = thread::spawn(move || {
        serve(
            wires.agent_in,
            wires.agent_out,
            |_| {},
            values(move |_, call: &Call| {
                started_tx.lock().send(()).unwrap();
                while !call.stop().is_stopped() {
                    thread::yield_now();
                }
                Err(json!("canceled"))
            }),
        )
    });
    let mut out = wires.client_out;
    write_frame(
        &mut out,
        &ToAgent::Hello {
            protocol: PROTOCOL,
            version: "test".into(),
        },
    )
    .unwrap();
    write_frame(
        &mut out,
        &ToAgent::Call {
            id: 1,
            request: json!("fetch"),
            stopped: false,
        },
    )
    .unwrap();
    started.recv().unwrap();
    drop(out);
    server.join().unwrap().unwrap();
    drop(wires.client_in);
}

#[test]
fn a_question_started_after_input_closes_cannot_wait_for_an_answer() {
    let mut wires = wires();
    let (send, receive) = mpsc::channel();
    let server = thread::spawn(move || {
        serve(
            wires.agent_in,
            wires.agent_out,
            |events| send.send(events).unwrap(),
            values(|request, _| Ok(request)),
        )
    });
    write_frame(
        &mut wires.client_out,
        &ToAgent::Hello {
            protocol: PROTOCOL,
            version: "test".into(),
        },
    )
    .unwrap();
    let events = receive.recv().unwrap();
    drop(wires.client_out);
    server.join().unwrap().unwrap();
    let (done, answered) = mpsc::channel();
    thread::spawn(move || done.send(events.ask(json!("ready?"))).ok());
    assert_eq!(
        answered.recv_timeout(std::time::Duration::from_secs(2)),
        Ok(None)
    );
    drop(wires.client_in);
}

#[test]
fn an_agent_that_dies_fails_the_waiting_call_and_every_later_one() {
    let wires = wires();
    let agent = thread::spawn(move || {
        let mut input = wires.agent_in;
        let mut output = wires.agent_out;
        let _: Option<ToAgent> = read_frame(&mut input).unwrap();
        write_frame(
            &mut output,
            &FromAgent::Welcome {
                protocol: PROTOCOL,
                version: "test".into(),
            },
        )
        .unwrap();
        let _: Option<ToAgent> = read_frame(&mut input).unwrap();
    });
    let client = Client::connect(wires.client_in, wires.client_out).unwrap();
    assert!(matches!(
        client.call(json!("status"), None),
        Err(AgentError::Gone(_))
    ));
    agent.join().unwrap();
    assert!(matches!(
        client.call(json!("status"), None),
        Err(AgentError::Gone(_))
    ));
}

#[test]
fn another_protocol_is_refused_at_the_handshake() {
    let wires = wires();
    thread::spawn(move || {
        let mut input = wires.agent_in;
        let mut output = wires.agent_out;
        let _: Option<ToAgent> = read_frame(&mut input).unwrap();
        write_frame(
            &mut output,
            &FromAgent::Welcome {
                protocol: PROTOCOL + 1,
                version: "old".into(),
            },
        )
        .unwrap();
    });
    let refused = Client::connect(wires.client_in, wires.client_out).err();
    assert!(matches!(
        refused,
        Some(AgentError::Protocol { agent, .. }) if agent == PROTOCOL + 1
    ));
}

#[test]
fn an_agent_hears_another_protocol_and_leaves_after_saying_its_own() {
    let wires = wires();
    let server = thread::spawn(move || {
        serve(
            wires.agent_in,
            wires.agent_out,
            |_| {},
            values(|r, _| Ok(r)),
        )
    });
    let mut out = wires.client_out;
    let mut input = wires.client_in;
    write_frame(
        &mut out,
        &ToAgent::Hello {
            protocol: PROTOCOL + 1,
            version: "new".into(),
        },
    )
    .unwrap();
    let welcome: Option<FromAgent> = read_frame(&mut input).unwrap();
    assert!(matches!(
        welcome,
        Some(FromAgent::Welcome { protocol, .. }) if protocol == PROTOCOL
    ));
    server.join().unwrap().unwrap();
}

#[test]
fn the_chunks_of_a_call_arrive_in_order_before_its_answer() {
    let (client, _server) = pair(Box::new(|_, call| {
        for n in 0..50 {
            assert!(call.chunk(raw(json!(n))));
        }
        Ok(json!("done"))
    }));
    let mut seen = Vec::new();
    let answer = client
        .call_streaming(json!("walk"), &|| false, &mut |chunk| {
            seen.push(serde_json::from_str::<Value>(chunk.get()).unwrap())
        })
        .unwrap();
    assert_eq!(plain(answer), Ok(json!("done")));
    assert_eq!(seen, (0..50).map(|n| json!(n)).collect::<Vec<_>>());
}

#[test]
fn an_event_reaches_the_client_without_a_call() {
    let wires = wires();
    let (heard_tx, heard) = mpsc::channel();
    thread::spawn(move || {
        serve(
            wires.agent_in,
            wires.agent_out,
            |events| {
                assert!(events.send(json!({ "changed": "index" })));
            },
            values(|r, _| Ok(r)),
        )
    });
    let heard_tx = parking_lot::Mutex::new(heard_tx);
    let _client = Client::connect_with_events(wires.client_in, wires.client_out, move |event| {
        heard_tx.lock().send(event).ok();
    })
    .unwrap();
    assert_eq!(
        heard
            .recv_timeout(std::time::Duration::from_secs(10))
            .unwrap(),
        json!({ "changed": "index" })
    );
}

#[test]
fn a_cancel_gets_through_a_stream_that_never_pauses() {
    let (client, _server) = pair(Box::new(|_, call| {
        while !call.stop().is_stopped() {
            call.chunk(raw(json!("row")));
        }
        Err(json!("canceled"))
    }));
    let seen = std::cell::Cell::new(0);
    let answer = client
        .call_streaming(json!("walk"), &|| seen.get() >= 3, &mut |_| {
            seen.set(seen.get() + 1);
        })
        .unwrap();
    assert_eq!(plain(answer), Err(json!("canceled")));
}

#[test]
fn a_call_asks_the_window_and_waits_for_its_answer() {
    let wires = wires();
    let asker: Arc<parking_lot::Mutex<Option<agent::Events>>> = Arc::default();
    let kept = asker.clone();
    thread::spawn(move || {
        serve(
            wires.agent_in,
            wires.agent_out,
            move |events| *kept.lock() = Some(events),
            values(move |request, _| {
                let events = asker.lock().clone().unwrap();
                Ok(json!([
                    events.ask(request.clone()),
                    events.ask(json!("second"))
                ]))
            }),
        )
    });
    let client = Client::connect_with(
        wires.client_in,
        wires.client_out,
        |_| {},
        |question, _| json!({ "heard": question }),
    )
    .unwrap();
    assert_eq!(
        plain(client.call(json!("secret?"), None).unwrap()),
        Ok(json!([{ "heard": "secret?" }, { "heard": "second" }]))
    );
}

#[test]
fn a_call_stopped_before_it_was_sent_starts_stopped() {
    let (client, _server) = pair(Box::new(|_, call| Ok(json!(call.stop().is_stopped()))));
    let stop = NetworkStop::default();
    stop.stop();
    assert_eq!(
        plain(client.call(json!("delete"), Some(&stop)).unwrap()),
        Ok(json!(true))
    );
    assert_eq!(
        plain(client.call(json!("delete"), None).unwrap()),
        Ok(json!(false))
    );
}

#[test]
fn dropping_the_client_closes_the_agents_input() {
    let (client, server) = pair(Box::new(|request, _| Ok(request)));
    let (done, ended) = mpsc::channel();
    thread::spawn(move || done.send(server.join().unwrap()).ok());
    drop(client);
    ended
        .recv_timeout(std::time::Duration::from_secs(3))
        .unwrap()
        .unwrap();
}

#[test]
fn panic_finishes_the_call() {
    let (client, _server) = pair(Box::new(|_, _| panic!("worker")));
    let (send, receive) = mpsc::channel();
    thread::spawn(move || {
        let _ = send.send(client.call(Value::Null, None));
    });
    let outcome = receive
        .recv_timeout(std::time::Duration::from_secs(3))
        .unwrap()
        .unwrap();
    assert!(outcome.unwrap_err().get().contains("uncertain"));
}

#[test]
fn unsent_request_does_not_disconnect_client() {
    struct Invalid;
    impl serde::Serialize for Invalid {
        fn serialize<S: serde::Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
            Err(serde::ser::Error::custom("local encoding error"))
        }
    }
    let (client, _server) = pair(Box::new(|request, _| Ok(request)));
    assert!(
        client
            .call_streaming(Invalid, &|| false, &mut |_| {})
            .is_err()
    );
    assert!(!client.is_gone());
    assert!(client.call(Value::Null, None).is_ok());
}
