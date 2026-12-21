use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use serde_json::value::RawValue;

pub type Json = Box<RawValue>;
use std::io::{self, Read, Write};

pub const PROTOCOL: u32 = 5;

const LARGEST_FRAME: u32 = 256 * 1024 * 1024;

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "frame", rename_all = "camelCase")]
pub enum RequestFrame<T> {
    Hello {
        protocol: u32,
        version: String,
    },
    Call {
        id: u64,
        request: T,
        #[serde(default)]
        stopped: bool,
    },
    Cancel {
        id: u64,
    },
    Answer {
        id: u64,
        answer: Value,
    },
}

pub type ToAgent = RequestFrame<Value>;

#[derive(Serialize, Deserialize)]
pub(crate) struct Greeting {
    #[serde(flatten)]
    pub(crate) hello: ToAgent,
    #[serde(default)]
    pub(crate) parts: bool,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "frame", content = "body", rename_all = "camelCase")]
pub enum FromAgent {
    Welcome {
        protocol: u32,
        version: String,
    },
    Reply {
        id: u64,
        outcome: Result<Json, Json>,
    },
    Chunk {
        id: u64,
        data: Json,
    },
    Event {
        event: Value,
    },
    Ask {
        id: u64,
        question: Value,
    },
    WithdrawAsk {
        id: u64,
    },
}

pub fn write_frame<W: Write + ?Sized>(output: &mut W, frame: &impl Serialize) -> io::Result<()> {
    let body = serde_json::to_vec(frame)?;
    write_parts(output, &[&body])
}

pub(crate) fn write_parts(output: &mut (impl Write + ?Sized), parts: &[&[u8]]) -> io::Result<()> {
    let size: usize = parts.iter().map(|part| part.len()).sum();
    let length = frame_length(size)?;
    write_checked(output, parts, length)
}

pub(crate) fn frame_length(size: usize) -> io::Result<u32> {
    u32::try_from(size)
        .ok()
        .filter(|length| *length <= LARGEST_FRAME)
        .ok_or_else(|| invalid(format!("a frame of {size} bytes is too large")))
}

pub(crate) fn write_checked(
    output: &mut (impl Write + ?Sized),
    parts: &[&[u8]],
    length: u32,
) -> io::Result<()> {
    output.write_all(&length.to_le_bytes())?;
    for part in parts {
        output.write_all(part)?;
    }
    output.flush()
}

pub(crate) fn write_response(
    output: &mut (impl Write + ?Sized),
    frame: &FromAgent,
    parts: bool,
) -> io::Result<()> {
    write_bounded_response(output, frame, LARGEST_FRAME as usize, parts)
}

fn write_bounded_response(
    output: &mut (impl Write + ?Sized),
    frame: &FromAgent,
    limit: usize,
    parts: bool,
) -> io::Result<()> {
    let mut buffer = [0; 96];
    let mut head = io::Cursor::new(&mut buffer[..]);
    let (data, tail) = match frame {
        FromAgent::Reply { id, outcome } => {
            let (tag, data) = match outcome {
                Ok(data) => ("Ok", data),
                Err(data) => ("Err", data),
            };
            write!(
                head,
                r#"{{"frame":"reply","body":{{"id":{id},"outcome":{{"{tag}":"#
            )?;
            (data, "}}}")
        }
        FromAgent::Chunk { id, data } => {
            write!(head, r#"{{"frame":"chunk","body":{{"id":{id},"data":"#)?;
            (data, "}}")
        }
        FromAgent::Event { .. } if parts => {
            let body = serde_json::to_vec(frame)?;
            return write_diagnostic(output, &[&body], limit);
        }
        _ => return write_frame(output, frame),
    };
    let used = head.position() as usize;
    let size = used + data.get().len() + tail.len();
    let slices = [&buffer[..used], data.get().as_bytes(), tail.as_bytes()];
    if size > limit
        && let FromAgent::Reply { id, outcome } = frame
    {
        if parts && outcome.is_err() {
            return write_diagnostic(output, &slices, limit);
        }
        let error = git_engine::GitError::Unavailable(format!(
            "The agent reply requires {size} bytes, exceeding the {limit}-byte frame limit."
        ));
        return write_frame(
            output,
            &FromAgent::Reply {
                id: *id,
                outcome: Err(serde_json::value::to_raw_value(&error)?),
            },
        );
    }
    write_parts(output, &slices)
}

fn write_diagnostic(
    output: &mut (impl Write + ?Sized),
    slices: &[&[u8]],
    limit: usize,
) -> io::Result<()> {
    if slices.iter().map(|s| s.len()).sum::<usize>() <= limit {
        return write_parts(output, slices);
    }
    output.write_all(&0u32.to_le_bytes())?;
    for slice in slices {
        for part in slice.chunks(limit.min(1024 * 1024)) {
            write_parts(output, &[part])?;
        }
    }
    write_parts(output, &[])
}

struct Diagnostic<'a, R> {
    part: std::io::Take<&'a mut R>,
    ended: bool,
    total: u32,
}

impl<R: Read> Read for Diagnostic<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.ended || buf.is_empty() {
            return Ok(0);
        }
        if self.part.limit() == 0 {
            let mut prefix = [0; 4];
            self.part.get_mut().read_exact(&mut prefix)?;
            let size = u32::from_le_bytes(prefix);
            if size == 0 {
                self.ended = true;
                return Ok(0);
            }
            if size > LARGEST_FRAME {
                return Err(invalid("oversized diagnostic fragment"));
            }
            self.total = self
                .total
                .checked_add(size)
                .ok_or_else(|| invalid("diagnostic exceeds 4 GiB"))?;
            self.part.set_limit(u64::from(size));
        }
        match self.part.read(buf)? {
            0 => Err(invalid("incomplete diagnostic fragment")),
            n => Ok(n),
        }
    }
}

pub fn read_frame<R: Read, T: DeserializeOwned>(input: &mut R) -> io::Result<Option<T>> {
    read_into(input, &mut Vec::new(), false)
}

pub(crate) fn read_into<R: Read, T: DeserializeOwned>(
    input: &mut R,
    scratch: &mut Vec<u8>,
    parts: bool,
) -> io::Result<Option<T>> {
    let mut length = [0; 4];
    match input.read_exact(&mut length) {
        Err(err) if err.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        read => read?,
    }
    let length = u32::from_le_bytes(length);
    if length == 0 && parts {
        let reader = Diagnostic {
            part: input.take(0),
            ended: false,
            total: 0,
        };
        return Ok(Some(serde_json::from_reader(io::BufReader::new(reader))?));
    }
    if length > LARGEST_FRAME {
        return Err(invalid(format!("a frame of {length} bytes is too large")));
    }
    let mut large = Vec::new();
    let body = if length <= 64 * 1024 {
        scratch
    } else {
        &mut large
    };
    let length = length as usize;
    if body.len() < length {
        body.resize(length, 0);
    }
    let body = &mut body[..length];
    input.read_exact(body)?;
    Ok(Some(serde_json::from_slice(body)?))
}

pub(crate) fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preflight_accepts_only_frames_within_the_limit() {
        assert_eq!(frame_length(LARGEST_FRAME as usize).unwrap(), LARGEST_FRAME);
        assert!(frame_length(LARGEST_FRAME as usize + 1).is_err());
    }

    #[test]
    fn review_oversized_failure_keeps_the_command_and_journal() {
        let mut output = git_engine::GitOutput::record(
            std::path::Path::new("."),
            "git push origin main".to_owned(),
            Some(1),
            "stdout\r\n",
            &"rejected\r\n".repeat(75),
            12,
        );
        let failure = |output: &git_engine::GitOutput| {
            let error = git_engine::GitError::from(git_engine::GitCommandError::from_output(
                output.clone(),
            ));
            FromAgent::Reply {
                id: 44,
                outcome: Err(serde_json::value::to_raw_value(&error).unwrap()),
            }
        };
        let len = serde_json::to_vec(&failure(&output)).unwrap().len();
        output.stderr.push_str(&"x".repeat(1385 - len));
        let frame = failure(&output);
        let expected = serde_json::to_vec(&frame).unwrap();
        assert_eq!(expected.len(), 1385);
        let mut bytes = Vec::new();
        let event = FromAgent::Event {
            event: serde_json::json!({"Command": output}),
        };
        write_bounded_response(&mut bytes, &event, 512, true).unwrap();
        write_bounded_response(&mut bytes, &frame, 512, true).unwrap();
        let next = FromAgent::Reply {
            id: 45,
            outcome: Ok(RawValue::NULL.to_owned()),
        };
        write_response(&mut bytes, &next, true).unwrap();
        let mut input = bytes.as_slice();
        let mut buf = Vec::new();
        for original in [event, frame, next] {
            let reply: FromAgent = read_into(&mut input, &mut buf, true).unwrap().unwrap();
            assert_eq!(
                serde_json::to_value(reply).unwrap(),
                serde_json::to_value(original).unwrap()
            );
        }
        assert!(input.is_empty());
    }

    #[test]
    fn diagnostic_fragments_require_opt_in_valid_lengths_and_a_terminator() {
        for (size, data) in [(LARGEST_FRAME + 1, ""), (4, "nu"), (4, "null")] {
            let mut input = vec![0; 4];
            input.extend(size.to_le_bytes());
            input.extend(data.as_bytes());
            assert!(read_into::<_, Value>(&mut input.as_slice(), &mut Vec::new(), true).is_err());
        }
        let mut bytes = Vec::new();
        write_diagnostic(&mut bytes, &[b"null"], 2).unwrap();
        assert!(read_frame::<_, Value>(&mut bytes.as_slice()).is_err());
        assert_eq!(
            read_into(&mut bytes.as_slice(), &mut Vec::new(), true).unwrap(),
            Some(Value::Null)
        );
    }

    #[test]
    fn oversized_replies_finish_their_call_and_preserve_the_next_frame() {
        let mut bytes = Vec::new();
        let id = u64::MAX;
        let raw = || serde_json::value::to_raw_value(&"ü".repeat(150)).unwrap();
        for outcome in [Ok(raw()), Err(raw())] {
            write_bounded_response(&mut bytes, &FromAgent::Reply { id, outcome }, 256, false)
                .unwrap();
        }
        write_response(
            &mut bytes,
            &FromAgent::Reply {
                id: 2,
                outcome: Ok(RawValue::NULL.to_owned()),
            },
            false,
        )
        .unwrap();
        let mut input = bytes.as_slice();
        for _ in 0..2 {
            let Some(FromAgent::Reply {
                id: got,
                outcome: Err(error),
            }) = read_frame(&mut input).unwrap()
            else {
                panic!("expected a transport error for the original call")
            };
            assert_eq!(got, id);
            let error: git_engine::GitError = serde_json::from_str(error.get()).unwrap();
            assert!(error.to_string().contains("256"));
        }
        assert!(matches!(
            read_frame(&mut input).unwrap(),
            Some(FromAgent::Reply {
                id: 2,
                outcome: Ok(_)
            })
        ));
        assert!(input.is_empty());
    }

    #[test]
    fn raw_calls_reach_the_same_request_and_stop_flag() {
        let paths = vec!["ünicode", "file name", "quoted\""];
        let call = RequestFrame::Call {
            id: 7,
            request: serde_json::value::to_raw_value(&paths).unwrap(),
            stopped: true,
        };
        let mut bytes = Vec::new();
        write_frame(&mut bytes, &call).unwrap();
        let Some(ToAgent::Call {
            id,
            request,
            stopped,
        }) = read_frame(&mut bytes.as_slice()).unwrap()
        else {
            panic!()
        };
        assert!(stopped);
        assert_eq!(id, 7);
        assert_eq!(request, serde_json::json!(paths));
    }

    #[test]
    fn replies_and_chunks_keep_their_exact_json() {
        let id = u64::MAX;
        let raw = || serde_json::value::to_raw_value(&"ü\\\"".repeat(4096)).unwrap();
        let mut frames = Vec::new();
        let mut expected = Vec::new();
        for frame in [
            FromAgent::Reply {
                id,
                outcome: Ok(raw()),
            },
            FromAgent::Reply {
                id,
                outcome: Err(raw()),
            },
            FromAgent::Chunk { id, data: raw() },
            FromAgent::WithdrawAsk { id },
        ] {
            write_response(&mut frames, &frame, true).unwrap();
            write_frame(&mut expected, &frame).unwrap();
        }
        assert_eq!(frames, expected);
        let mut input = frames.as_slice();
        let mut buf = Vec::new();
        for _ in 0..4 {
            assert!(
                read_into::<_, FromAgent>(&mut input, &mut buf, true)
                    .unwrap()
                    .is_some()
            );
        }
        assert!(
            read_into::<_, FromAgent>(&mut input, &mut buf, true)
                .unwrap()
                .is_none()
        );
    }
}
