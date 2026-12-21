use crate::DiffBatch;
use crate::backend::{Remote, Request, answer};
use diff_engine::{DiffRow, EolInfo, FileDiff, FileDiffEntry, Hunk, MoveScope};
use git_engine::{GitError, NetworkStop};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

pub(crate) trait PackedLines: Serialize + DeserializeOwned {
    type Wire: Serialize + DeserializeOwned;

    fn pack(self) -> Self::Wire;
    fn unpack(wire: Self::Wire) -> Self;
}

pub(crate) fn reply<T: PackedLines>(
    result: Result<T, GitError>,
    packed: bool,
) -> Result<agent::Json, agent::Json> {
    if packed {
        answer(result.map(T::pack))
    } else {
        answer(result)
    }
}

impl Remote {
    pub(crate) fn lines<T: PackedLines>(
        &self,
        request: &Request,
        stop: Option<&NetworkStop>,
        on_line: Option<&mut dyn FnMut(&str)>,
    ) -> Result<T, GitError> {
        if self.packed_lines {
            self.call(request, stop, on_line).map(T::unpack)
        } else {
            self.call(request, stop, on_line)
        }
    }
}

macro_rules! wire_rows {
    ($($kind:ident => $tag:ident { $($name:ident: $ty:ty),+ $(,)? }),+ $(,)?) => {
        #[derive(Serialize, Deserialize)]
        pub(crate) enum Line {
            $($tag($($ty),+)),+
        }

        impl From<DiffRow> for Line {
            fn from(row: DiffRow) -> Self {
                match row {
                    $(DiffRow::$kind { $($name),+ } => Self::$tag($($name),+)),+
                }
            }
        }

        impl From<Line> for DiffRow {
            fn from(row: Line) -> Self {
                match row {
                    $(Line::$tag($($name),+) => Self::$kind { $($name),+ }),+
                }
            }
        }
    };
}

wire_rows! {
    Context => C { old: u32, new: u32, text: String, no_newline: bool },
    Delete => D {
        old: u32,
        text: String,
        inline: Vec<(u32, u32)>,
        moved: bool,
        move_id: Option<u32>,
        move_scope: Option<MoveScope>,
        no_newline: bool,
    },
    Insert => I {
        new: u32,
        text: String,
        inline: Vec<(u32, u32)>,
        moved: bool,
        move_id: Option<u32>,
        move_scope: Option<MoveScope>,
        no_newline: bool,
    },
}

type Block = (u32, u32, u32, u32, String, Vec<Line>);

#[derive(Serialize, Deserialize)]
pub(crate) enum Diff {
    Text {
        hunks: Vec<Block>,
        eol: EolInfo,
        lossy_encoding: bool,
        language: Option<String>,
        old_total: u32,
        new_total: u32,
        old_text: Option<String>,
        new_text: Option<String>,
        converted: Option<String>,
    },
    Other(FileDiff),
}

impl PackedLines for FileDiff {
    type Wire = Diff;

    fn pack(self) -> Diff {
        match self {
            Self::Text {
                hunks,
                eol,
                lossy_encoding,
                language,
                old_total,
                new_total,
                old_text,
                new_text,
                converted,
            } => Diff::Text {
                hunks: hunks
                    .into_iter()
                    .map(|h| {
                        (
                            h.old_start,
                            h.old_lines,
                            h.new_start,
                            h.new_lines,
                            h.header,
                            h.rows.into_iter().map(Line::from).collect(),
                        )
                    })
                    .collect(),
                eol,
                lossy_encoding,
                language,
                old_total,
                new_total,
                old_text,
                new_text,
                converted,
            },
            other => Diff::Other(other),
        }
    }

    fn unpack(wire: Diff) -> Self {
        match wire {
            Diff::Text {
                hunks,
                eol,
                lossy_encoding,
                language,
                old_total,
                new_total,
                old_text,
                new_text,
                converted,
            } => Self::Text {
                hunks: hunks
                    .into_iter()
                    .map(
                        |(old_start, old_lines, new_start, new_lines, header, rows)| Hunk {
                            old_start,
                            old_lines,
                            new_start,
                            new_lines,
                            header,
                            rows: rows.into_iter().map(DiffRow::from).collect(),
                        },
                    )
                    .collect(),
                eol,
                lossy_encoding,
                language,
                old_total,
                new_total,
                old_text,
                new_text,
                converted,
            },
            Diff::Other(other) => other,
        }
    }
}

impl PackedLines for crate::DiffPreview {
    type Wire = (Diff, Option<crate::ImageSides>);

    fn pack(self) -> Self::Wire {
        (self.0.pack(), self.1)
    }

    fn unpack(wire: Self::Wire) -> Self {
        (FileDiff::unpack(wire.0), wire.1)
    }
}

impl PackedLines for DiffBatch {
    type Wire = Option<Vec<(String, Diff)>>;

    fn pack(self) -> Self::Wire {
        match self {
            Self::Ready { files } => {
                Some(files.into_iter().map(|f| (f.path, f.diff.pack())).collect())
            }
            Self::Superseded => None,
        }
    }

    fn unpack(wire: Self::Wire) -> Self {
        match wire {
            Some(files) => Self::Ready {
                files: files
                    .into_iter()
                    .map(|(path, diff)| FileDiffEntry {
                        path,
                        diff: FileDiff::unpack(diff),
                    })
                    .collect(),
            },
            None => Self::Superseded,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use diff_engine::LineEnding;

    fn round_trip<T: PackedLines>(value: T) {
        let expected = serde_json::to_vec(&value).unwrap();
        let data = serde_json::to_vec(&value.pack()).unwrap();
        let restored = T::unpack(serde_json::from_slice(&data).unwrap());
        assert_eq!(serde_json::to_vec(&restored).unwrap(), expected);
    }

    #[test]
    fn line_replies_preserve_move_details_encoding_and_batch_order() {
        let text = FileDiff::Text {
            hunks: vec![Hunk {
                old_start: 2,
                new_start: 4,
                old_lines: 1,
                new_lines: 3,
                header: "файл".into(),
                rows: vec![
                    DiffRow::Context {
                        old: 2,
                        new: 4,
                        text: "a".into(),
                        no_newline: true,
                    },
                    DiffRow::Delete {
                        old: 3,
                        text: "b".into(),
                        inline: vec![(0, 1)],
                        moved: true,
                        move_id: Some(8),
                        move_scope: Some(MoveScope::AcrossFiles),
                        no_newline: false,
                    },
                    DiffRow::Insert {
                        new: 5,
                        text: "c".into(),
                        inline: vec![(1, 2)],
                        moved: false,
                        move_id: None,
                        move_scope: Some(MoveScope::WithinFile),
                        no_newline: true,
                    },
                ],
            }],
            eol: EolInfo {
                old: LineEnding::Crlf,
                new: LineEnding::Lf,
                normalized: true,
            },
            lossy_encoding: true,
            language: Some("rust".into()),
            old_total: 23,
            new_total: 42,
            old_text: Some("old".into()),
            new_text: Some("new".into()),
            converted: Some("textconv".into()),
        };
        round_trip(text.clone());
        round_trip(DiffBatch::Ready {
            files: vec![
                FileDiffEntry {
                    path: "src/lib.rs".into(),
                    diff: text,
                },
                FileDiffEntry {
                    path: "second".into(),
                    diff: FileDiff::EmptyFile { added: false },
                },
            ],
        });
        round_trip(DiffBatch::Ready { files: Vec::new() });
        round_trip(DiffBatch::Superseded);
    }
}
