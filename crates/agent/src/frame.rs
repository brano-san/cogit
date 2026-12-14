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
    let length = u32::try_from(size)
        .ok()
        .filter(|length| *length <= LARGEST_FRAME)
        .ok_or_else(|| invalid(format!("a frame of {size} bytes is too large")))?;
    output.write_all(&length.to_le_bytes())?;
    for part in parts {
        output.write_all(part)?;
    }
    output.flush()
}

pub(crate) fn write_response(
    output: &mut (impl Write + ?Sized),
    frame: &FromAgent,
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
        _ => return write_frame(output, frame),
    };
    let used = head.position() as usize;
    write_parts(
        output,
        &[&buffer[..used], data.get().as_bytes(), tail.as_bytes()],
    )
}

pub fn read_frame<R: Read, T: DeserializeOwned>(input: &mut R) -> io::Result<Option<T>> {
    read_into(input, &mut Vec::new())
}

pub(crate) fn read_into<R: Read, T: DeserializeOwned>(
    input: &mut R,
    scratch: &mut Vec<u8>,
) -> io::Result<Option<T>> {
    let mut length = [0; 4];
    match input.read_exact(&mut length) {
        Err(err) if err.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        read => read?,
    }
    let length = u32::from_le_bytes(length);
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
            write_response(&mut frames, &frame).unwrap();
            write_frame(&mut expected, &frame).unwrap();
        }
        assert_eq!(frames, expected);
        let mut input = frames.as_slice();
        let mut buf = Vec::new();
        for _ in 0..4 {
            assert!(
                read_into::<_, FromAgent>(&mut input, &mut buf)
                    .unwrap()
                    .is_some()
            );
        }
        assert!(
            read_into::<_, FromAgent>(&mut input, &mut buf)
                .unwrap()
                .is_none()
        );
    }
}
