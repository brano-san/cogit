//! Two sides of a file turned into what the Diff panel draws, and a selection applied back.

use crate::{AppState, DiffBatch, Recovery, RepoId};
use std::borrow::Cow;

/// What `file_content` read.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum FileContent {
    Text {
        text: String,
    },
    Binary {
        #[specta(type = specta_typescript::Number)]
        size: u64,
    },
    TooLarge {
        #[specta(type = specta_typescript::Number)]
        size: u64,
        #[specta(type = specta_typescript::Number)]
        limit: u64,
    },
    /// Not on that side: deleted, or never there.
    Missing,
}

pub(crate) fn patch_of(
    handle: &git_engine::RepoHandle,
    request: &diff_engine::PatchRequest,
    spec: &git_engine::DiffSpec,
    reverse: bool,
    (old, new): git_engine::DiffSides,
) -> Result<String, git_engine::GitError> {
    // A stand-in character only means a lost byte where a side is not UTF-8: the same
    // character written in valid UTF-8 is just text (an icon font's, say).
    let lossy = |side: &Option<Vec<u8>>| {
        side.as_deref()
            .is_some_and(|b| std::str::from_utf8(b).is_err())
    };
    if diff_engine::carries_undecoded_bytes(request) && (lossy(&old) || lossy(&new)) {
        return Err(git_engine::GitError::InvalidState(format!(
            "{} is not valid UTF-8: stage or discard it whole, not line by line",
            request.path
        )));
    }
    let shape = diff_engine::PatchShape {
        reverse,
        old_exists: old.is_some(),
        new_exists: new.is_some(),
        new_mode: handle
            .side_modes(spec, &request.path, &request.path)
            .1
            .and_then(|mode| u32::from_str_radix(&mode, 8).ok()),
    };
    let sides = diff_engine::PatchSides {
        old: old.as_deref().unwrap_or_default(),
        new: new.as_deref().unwrap_or_default(),
    };
    diff_engine::build_patch(request, shape, sides).map_err(|err| match err {
        diff_engine::PatchError::NothingSelected => {
            git_engine::GitError::InvalidState(err.to_string())
        }
        _ => git_engine::GitError::InvalidState(format!("{}: {err}", request.path)),
    })
}

pub type ImageSides = (Option<String>, Option<String>);
pub type DiffPreview = (diff_engine::FileDiff, Option<ImageSides>);

pub(crate) enum Input<'a> {
    Original,
    Edited(Vec<u8>),
    Preview(&'a mut Option<ImageSides>),
}

fn encode_images(old: Option<Vec<u8>>, new: Option<Vec<u8>>) -> ImageSides {
    let encode = |bytes: Option<Vec<u8>>| {
        bytes.and_then(|data| {
            diff_engine::image_mime(&data).map(|mime| diff_engine::data_url(mime, &data))
        })
    };
    (encode(old), encode(new))
}

const DIFFED_TOGETHER: usize = 256;

impl AppState {
    pub(crate) fn local_diff_preview(
        &self,
        repo: RepoId,
        spec: &git_engine::DiffSpec,
        path: &str,
        options: &diff_engine::DiffOptions,
    ) -> Result<DiffPreview, git_engine::GitError> {
        let mut images = None;
        let diff = self.diff_with(repo, spec, path, options, Input::Preview(&mut images))?;
        Ok((diff, images))
    }

    pub(crate) fn local_diff_file(
        &self,
        repo: RepoId,
        spec: &git_engine::DiffSpec,
        path: &str,
        options: &diff_engine::DiffOptions,
    ) -> Result<diff_engine::FileDiff, git_engine::GitError> {
        self.diff_with(repo, spec, path, options, Input::Original)
    }

    /// The working file as the editor holds it: the bytes its save would write stand in
    /// for the file on disk, so the live diff is the one the saved file will show.
    pub(crate) fn local_diff_edited(
        &self,
        repo: RepoId,
        spec: &git_engine::DiffSpec,
        path: &str,
        text: &str,
        shape: git_engine::editable::Shape,
        options: &diff_engine::DiffOptions,
    ) -> Result<diff_engine::FileDiff, git_engine::GitError> {
        let edited = git_engine::editable::encode(text, shape)?;
        self.diff_with(repo, spec, path, options, Input::Edited(edited))
    }

    fn diff_with(
        &self,
        repo: RepoId,
        spec: &git_engine::DiffSpec,
        path: &str,
        options: &diff_engine::DiffOptions,
        input: Input<'_>,
    ) -> Result<diff_engine::FileDiff, git_engine::GitError> {
        let handle = self.handle(repo)?;
        let snapshot = handle.diff_snapshot(spec)?;
        if matches!(spec, git_engine::DiffSpec::CommitVsParent { .. })
            && let Some((owner, projection)) = self.projection.lock().entry.as_ref()
            && *owner == repo
        {
            snapshot.reuse_projection(projection);
        }
        diff_in(
            &handle,
            &snapshot,
            &mut handle.diff_attributes(),
            spec,
            path,
            options,
            input,
        )
    }
}

pub(crate) fn diff_in(
    handle: &git_engine::RepoHandle,
    snapshot: &git_engine::DiffSnapshot<'_>,
    attributes: &mut git_engine::DiffAttributes<'_>,
    spec: &git_engine::DiffSpec,
    path: &str,
    options: &diff_engine::DiffOptions,
    input: Input<'_>,
) -> Result<diff_engine::FileDiff, git_engine::GitError> {
    let old_path = snapshot.rename_source(path)?.unwrap_or(path);
    if let Some(diff) = too_large(snapshot.sizes(old_path, path)?, options.text_limit()) {
        return Ok(named(diff, snapshot, (old_path, path)));
    }
    let limit = matches!(input, Input::Preview(_)).then_some(diff_engine::MAX_IMAGE_BYTES);
    let (old, new) = snapshot.sides_with_limit(old_path, path, limit)?;
    let (new, images) = match input {
        Input::Edited(bytes) => (Some(bytes), None),
        Input::Original => (new, None),
        Input::Preview(images) => (new, Some(images)),
    };
    if old.is_none() && new.is_none() {
        return pointer_diff(handle, spec, path);
    }

    let diff = match convert(handle, attributes, path, old.as_deref(), new.as_deref()) {
        Some((label, old_bytes, new_bytes)) => mark_converted(
            diff_engine::diff_one_as(
                path,
                &old_bytes,
                &new_bytes,
                options,
                &diff_engine::Content::Text,
            ),
            label,
        ),
        None => diff_engine::diff_one_as(
            path,
            old.as_deref().unwrap_or_default(),
            new.as_deref().unwrap_or_default(),
            options,
            &content(attributes.content(path)),
        ),
    };
    let diff = finish_diff(
        diff,
        handle,
        snapshot,
        spec,
        (old_path, path),
        (old.is_some(), new.is_some()),
    );
    if let Some(images) = images
        && matches!(diff, diff_engine::FileDiff::Image { .. })
    {
        *images = Some(encode_images(old, new));
    }
    Ok(diff)
}

fn finish_diff(
    diff: diff_engine::FileDiff,
    handle: &git_engine::RepoHandle,
    snapshot: &git_engine::DiffSnapshot<'_>,
    spec: &git_engine::DiffSpec,
    paths: (&str, &str),
    present: (bool, bool),
) -> diff_engine::FileDiff {
    let diff = explain_unchanged(diff, handle, spec, paths, present);
    named(mark_absent(diff, present), snapshot, paths)
}

impl AppState {
    /// The side of `path` the spec shows, whole and read-only: an unchanged or ignored file in
    /// the Diff panel. Decoded as its diff would be; past `limit` (the text limit unless Show
    /// anyway raised it, never past the image cap) only its size is read.
    pub(crate) fn local_file_content(
        &self,
        repo: RepoId,
        spec: &git_engine::DiffSpec,
        path: &str,
        limit: Option<u64>,
    ) -> Result<FileContent, git_engine::GitError> {
        let handle = self.handle(repo)?;
        let limit = limit
            .unwrap_or(diff_engine::MAX_TEXT_BYTES)
            .min(diff_engine::MAX_IMAGE_BYTES);
        let snapshot = handle.diff_snapshot(spec)?;
        let Some(size) = snapshot.sizes(path, path)?.1 else {
            return Ok(FileContent::Missing);
        };
        if size >= limit {
            return Ok(FileContent::TooLarge { size, limit });
        }
        let Some(bytes) = snapshot.sides(path, path)?.1 else {
            return Ok(FileContent::Missing);
        };
        let mut attributes = handle.diff_attributes();
        let bytes = convert(&handle, &mut attributes, path, None, Some(&bytes))
            .map(|(_, _, decoded)| decoded.into_owned())
            .unwrap_or(bytes);
        let declared = matches!(
            content(attributes.content(path)),
            diff_engine::Content::Binary(_)
        );
        if declared || diff_engine::invalid_character(&bytes).is_some() {
            return Ok(FileContent::Binary { size });
        }
        Ok(FileContent::Text {
            text: String::from_utf8(bytes)
                .unwrap_or_else(|err| String::from_utf8_lossy(err.as_bytes()).into_owned()),
        })
    }

    /// Every file of a commit in one call. Blocking: reads are sequential, only the diffing
    /// is parallel, and the caller wraps it in `spawn_blocking` (doc/08-diff-engine.md §9).
    pub(crate) fn local_diff_files(
        &self,
        repo: RepoId,
        spec: &git_engine::DiffSpec,
        paths: &[String],
        options: &diff_engine::DiffOptions,
        request: u32,
    ) -> Result<DiffBatch, git_engine::GitError> {
        if !self.claim_diff_request(repo, request) {
            return Ok(DiffBatch::Superseded);
        }

        let handle = self.handle(repo)?;
        if paths.is_empty() || !self.diff_request_is_current(repo, request) {
            return Ok(self.answer(repo, request, Vec::new()));
        }
        // The spec resolved once for every path: per path it cost a revision walk, an
        // index read and, for each path the old tree lacks, a tree diff with renames.
        let mut snapshot = handle.diff_snapshot(spec)?;
        let names = paths.iter().map(String::as_str);
        snapshot.prepare_roots(names.clone(), names, &|| {
            !self.diff_request_is_current(repo, request)
        });
        let mut attributes = handle.diff_attributes();
        // Per text diff, in its order: the old path of a rename, and which sides exist,
        // for a file whose bytes are equal.
        let mut sides = Vec::new();
        let mut inputs = Vec::with_capacity(paths.len().min(DIFFED_TOGETHER));
        let mut diffed = Vec::new();
        let mut summaries = Vec::new();

        for (index, path) in paths.iter().enumerate() {
            // Between files, never inside one: `imara-diff` cannot be interrupted part-way.
            if !self.diff_request_is_current(repo, request) {
                return Ok(DiffBatch::Superseded);
            }

            let source = snapshot.rename_source(path)?;
            let old_path = source.unwrap_or(path);
            if let Some(diff) = too_large(snapshot.sizes(old_path, path)?, options.text_limit()) {
                summaries.push((
                    index,
                    diff_engine::FileDiffEntry {
                        path: path.clone(),
                        diff: named(diff, &snapshot, (old_path, path)),
                    },
                ));
                continue;
            }
            let (old, new) = snapshot.sides(old_path, path)?;
            if old.is_none() && new.is_none() {
                summaries.push((
                    index,
                    diff_engine::FileDiffEntry {
                        path: path.clone(),
                        diff: pointer_diff(&handle, spec, path)?,
                    },
                ));
                continue;
            }
            if let Some((label, old_bytes, new_bytes)) = convert(
                &handle,
                &mut attributes,
                path,
                old.as_deref(),
                new.as_deref(),
            ) {
                let diff = diff_engine::diff_one_as(
                    path,
                    &old_bytes,
                    &new_bytes,
                    options,
                    &diff_engine::Content::Text,
                );
                summaries.push((
                    index,
                    diff_engine::FileDiffEntry {
                        path: path.clone(),
                        diff: finish_diff(
                            mark_converted(diff, label),
                            &handle,
                            &snapshot,
                            spec,
                            (old_path, path),
                            (old.is_some(), new.is_some()),
                        ),
                    },
                ));
                continue;
            }
            sides.push((source, (old.is_some(), new.is_some())));
            inputs.push(diff_engine::FileInput {
                path: path.clone(),
                old: old.unwrap_or_default(),
                new: new.unwrap_or_default(),
                content: content(attributes.content(path)),
            });
            if inputs.len() == DIFFED_TOGETHER {
                let next = Vec::with_capacity((paths.len() - index - 1).min(DIFFED_TOGETHER));
                diffed.extend(diff_engine::diff_each(
                    std::mem::replace(&mut inputs, next),
                    options,
                ));
            }
        }
        diffed.extend(diff_engine::diff_each(inputs, options));
        if options.detect_moves {
            diff_engine::link_moves_across_files(&mut diffed);
        }

        let mut texts = diffed
            .into_iter()
            .zip(sides)
            .map(|(entry, (source, present))| {
                let diff_engine::FileDiffEntry { path, diff } = entry;
                let old_path = source.unwrap_or(&path);
                let diff = finish_diff(diff, &handle, &snapshot, spec, (old_path, &path), present);
                diff_engine::FileDiffEntry { diff, path }
            });
        if summaries.is_empty() {
            return Ok(self.answer(repo, request, texts.collect()));
        }
        let mut summaries = summaries.into_iter().peekable();
        let mut files = Vec::with_capacity(paths.len());
        files.extend((0..paths.len()).filter_map(|index| {
            if let Some((_, entry)) = summaries.next_if(|(at, _)| *at == index) {
                Some(entry)
            } else {
                texts.next()
            }
        }));
        Ok(self.answer(repo, request, files))
    }

    /// The batch, unless a newer request came in while it was made.
    fn answer(
        &self,
        repo: RepoId,
        request: u32,
        files: Vec<diff_engine::FileDiffEntry>,
    ) -> DiffBatch {
        if self.diff_request_is_current(repo, request) {
            DiffBatch::Ready { files }
        } else {
            DiffBatch::Superseded
        }
    }

    /// An older request never displaces a newer one, so responses cannot arrive out of order.
    fn claim_diff_request(&self, repo: RepoId, request: u32) -> bool {
        let mut newest = self.newest_diff.write();
        match newest.get(&repo) {
            Some(&seen) if seen > request => false,
            _ => {
                newest.insert(repo, request);
                true
            }
        }
    }

    fn diff_request_is_current(&self, repo: RepoId, request: u32) -> bool {
        self.newest_diff.read().get(&repo) == Some(&request)
    }

    /// Built and applied in one step: a half-applied selection is the damage R-04 warns of.
    pub(crate) fn local_stage_selection(
        &self,
        repo: RepoId,
        request: &diff_engine::PatchRequest,
        reverse: bool,
    ) -> Result<(), git_engine::GitError> {
        // Unstage is the reverse of the diff of the index against HEAD; Stage goes forward
        // on the diff of the working tree against the index.
        let spec = if reverse {
            git_engine::DiffSpec::IndexVsHead
        } else {
            git_engine::DiffSpec::WorkTreeVsIndex
        };
        let patch = self.selection_patch(repo, request, &spec, reverse)?;
        let _quiet = self.quiet(repo);
        self.handle(repo)?.apply_patch(&patch, reverse)
    }

    /// The reversed patch is journalled, so undo puts back exactly those lines (R-106).
    pub(crate) fn local_discard_selection(
        &self,
        repo: RepoId,
        request: &diff_engine::PatchRequest,
    ) -> Result<(), git_engine::GitError> {
        let spec = git_engine::DiffSpec::WorkTreeVsIndex;
        let patch = self.selection_patch(repo, request, &spec, true)?;
        let _quiet = self.quiet(repo);
        self.handle(repo)?
            .apply_patch_to(&patch, true, git_engine::PatchTarget::WorkTree)?;
        self.record(
            repo,
            format!("Discard lines in {}", request.path),
            Recovery::Patch {
                path: request.path.clone(),
                patch,
                reverse: false,
                index: false,
            },
        );
        Ok(())
    }

    /// Whether the file is there on each side decides `/dev/null` in the envelope; the
    /// hunks cannot tell a new file from lines added to the top of an empty-context diff.
    pub(crate) fn selection_patch(
        &self,
        repo: RepoId,
        request: &diff_engine::PatchRequest,
        spec: &git_engine::DiffSpec,
        reverse: bool,
    ) -> Result<String, git_engine::GitError> {
        let handle = self.handle(repo)?;
        let sides = handle.patch_sides(spec, &request.path)?;
        patch_of(&handle, request, spec, reverse, sides)
    }

    pub(crate) fn local_merge_preview(
        &self,
        repo: RepoId,
        path: &str,
    ) -> Result<Vec<diff_engine::Region>, git_engine::GitError> {
        let handle = self.handle(repo)?;
        if crate::conflicts::too_large(&handle, path)? {
            return Err(git_engine::GitError::InvalidState(format!(
                "{path} is too large to merge here: take one side whole or use the external tool"
            )));
        }
        let sides = handle.conflict_sides(path)?;
        if !sides.is_text() {
            return Err(git_engine::GitError::InvalidState(format!(
                "{path} is binary or not UTF-8: take one side whole"
            )));
        }
        // An absent side merged as an empty file reads as "every line deleted", and taking
        // it would keep the file, empty, instead of deleting it.
        if sides.ours.is_none() || sides.theirs.is_none() {
            return Err(git_engine::GitError::InvalidState(format!(
                "{path} was deleted on one side: keep one side or delete the file"
            )));
        }
        let sides = sides.to_text();
        Ok(diff_engine::merge3_with_syntax(
            sides.base.as_deref().unwrap_or_default(),
            sides.ours.as_deref().unwrap_or_default(),
            sides.theirs.as_deref().unwrap_or_default(),
            diff_engine::merge_grammar_for_path(path),
        ))
    }

    pub(crate) fn local_image_sides(
        &self,
        repo: RepoId,
        spec: &git_engine::DiffSpec,
        path: &str,
    ) -> Result<(Option<String>, Option<String>), git_engine::GitError> {
        let handle = self.handle(repo)?;
        let snapshot = handle.diff_snapshot(spec)?;
        let old_path = snapshot.rename_source(path)?.unwrap_or(path);
        if too_large(
            snapshot.sizes(old_path, path)?,
            diff_engine::MAX_IMAGE_BYTES,
        )
        .is_some()
        {
            return Err(git_engine::GitError::InvalidState(
                "Image exceeds the preview size limit".to_owned(),
            ));
        }
        let (old, new) =
            snapshot.sides_with_limit(old_path, path, Some(diff_engine::MAX_IMAGE_BYTES))?;
        Ok(encode_images(old, new))
    }
}

/// `diff.<driver>.textconv` first, as `git diff` shows such a file; else a side in UTF-16
/// by its BOM, or in `working-tree-encoding` when it is not UTF-8, decoded to UTF-8. The
/// label says which; `None` leaves the bytes as they are.
type Converted<'a> = (String, Cow<'a, [u8]>, Cow<'a, [u8]>);

fn convert<'a>(
    handle: &git_engine::RepoHandle,
    attributes: &mut git_engine::DiffAttributes<'_>,
    path: &str,
    old: Option<&'a [u8]>,
    new: Option<&'a [u8]>,
) -> Option<Converted<'a>> {
    if let Some(command) = handle.textconv_command(attributes, path) {
        let run = |side: Option<&[u8]>| match side {
            Some(bytes) => handle.textconv(&command, path, bytes).map_err(|err| {
                tracing::error!(error = ?err, path, context = "textconv");
            }),
            None => Ok(Vec::new()),
        };
        return match (run(old), run(new)) {
            (Ok(old), Ok(new)) => Some((
                format!("textconv: {command}"),
                Cow::Owned(old),
                Cow::Owned(new),
            )),
            _ => None,
        };
    }
    let declared = attributes
        .value(path, "working-tree-encoding")
        .and_then(|label| encoding_rs::Encoding::for_label(label.as_bytes()))
        .or_else(|| handle.fallback_encoding());
    let decode = |side: Option<&[u8]>| {
        let bytes = side.unwrap_or_default();
        let (encoding, skip) = match encoding_rs::Encoding::for_bom(bytes) {
            Some((encoding, len)) if encoding != encoding_rs::UTF_8 => (encoding, len),
            Some(_) => return Some(None),
            None if declared.is_some() && std::str::from_utf8(bytes).is_err() => (declared?, 0),
            None => return Some(None),
        };
        let text = encoding.decode_without_bom_handling_and_without_replacement(&bytes[skip..])?;
        Some(Some((encoding, text.into_owned().into_bytes())))
    };
    match (decode(old)?, decode(new)?) {
        (None, None) => None,
        (old_decoded, new_decoded) => {
            let kind = attributes.content(path);
            if matches!(kind, git_engine::DiffContent::Binary(_)) {
                return None;
            }
            for bytes in [old, new].into_iter().flatten() {
                if diff_engine::image_mime(bytes).is_some()
                    || (kind == git_engine::DiffContent::Detect
                        && encoding_rs::Encoding::for_bom(bytes).is_none()
                        && diff_engine::invalid_character(bytes).is_some())
                {
                    return None;
                }
            }
            let name = old_decoded
                .as_ref()
                .or(new_decoded.as_ref())
                .map(|(encoding, _)| encoding.name())
                .unwrap_or_default();
            let pick = |decoded: Option<(&encoding_rs::Encoding, Vec<u8>)>,
                        side: Option<&'a [u8]>| {
                decoded.map_or_else(
                    || Cow::Borrowed(side.unwrap_or_default()),
                    |(_, bytes)| Cow::Owned(bytes),
                )
            };
            Some((
                format!("decoded from {name}"),
                pick(old_decoded, old),
                pick(new_decoded, new),
            ))
        }
    }
}

fn mark_converted(mut diff: diff_engine::FileDiff, label: String) -> diff_engine::FileDiff {
    if let diff_engine::FileDiff::Text { converted, .. } = &mut diff {
        *converted = Some(label);
    }
    diff
}

/// Equal bytes, and yet the file list shows the file as changed: its mode changed, or an
/// empty file came or went.
fn explain_unchanged(
    diff: diff_engine::FileDiff,
    handle: &git_engine::RepoHandle,
    spec: &git_engine::DiffSpec,
    (old_path, path): (&str, &str),
    present: (bool, bool),
) -> diff_engine::FileDiff {
    use diff_engine::FileDiff;
    if !matches!(diff, FileDiff::Unchanged) {
        return diff;
    }
    match present {
        (false, true) => return FileDiff::EmptyFile { added: true },
        (true, false) => return FileDiff::EmptyFile { added: false },
        _ => {}
    }
    match handle.side_modes(spec, old_path, path) {
        (Some(old_mode), Some(new_mode)) if old_mode != new_mode => {
            FileDiff::ModeOnly { old_mode, new_mode }
        }
        _ => diff,
    }
}

/// `binary` or `-diff` in `.gitattributes` shows the file as git shows it, never as lines to
/// stage; `text` or `diff` shows lines whatever the bytes hold (R-531).
fn content(said: git_engine::DiffContent) -> diff_engine::Content {
    match said {
        git_engine::DiffContent::Detect => diff_engine::Content::Detect,
        git_engine::DiffContent::Text => diff_engine::Content::Text,
        git_engine::DiffContent::Binary(name) => diff_engine::Content::Binary(name.to_owned()),
    }
}

/// The engine sees bytes, and an absent side reads as empty: a summary says it is absent.
fn mark_absent(
    mut diff: diff_engine::FileDiff,
    (old_is, new_is): (bool, bool),
) -> diff_engine::FileDiff {
    use diff_engine::FileDiff;
    if let FileDiff::Binary { old, new, .. } | FileDiff::TooLarge { old, new, .. } = &mut diff {
        if !old_is {
            *old = None;
        }
        if !new_is {
            *new = None;
        }
    }
    diff
}

/// A summary names each side by its object id. Only a summary: finding the id of a working
/// file costs a read and a hash. Unnamed is still a summary, so a failure is logged.
fn named(
    mut diff: diff_engine::FileDiff,
    snapshot: &git_engine::DiffSnapshot<'_>,
    (old_path, path): (&str, &str),
) -> diff_engine::FileDiff {
    use diff_engine::FileDiff;
    let (FileDiff::Binary { old, new, .. } | FileDiff::TooLarge { old, new, .. }) = &mut diff
    else {
        return diff;
    };
    let (old_id, new_id) = match snapshot.ids(old_path, path) {
        Ok(ids) => ids,
        Err(err) => {
            tracing::error!(error = ?err, path, context = "naming the sides of a summarised diff");
            (None, None)
        }
    };
    for (side, id) in [(old, old_id), (new, new_id)] {
        if let Some(side) = side {
            side.id = id;
        }
    }
    diff
}

/// Past anything the diff shows — an image's cap: then neither side is read, or a
/// multi-gigabyte file goes into memory only to be summarised. Text past its own limit is
/// told apart once read.
fn too_large((old, new): (Option<u64>, Option<u64>), limit: u64) -> Option<diff_engine::FileDiff> {
    if old.unwrap_or(0).max(new.unwrap_or(0)) <= diff_engine::MAX_IMAGE_BYTES {
        return None;
    }
    let side = |size: Option<u64>| size.map(|size| diff_engine::BlobSide { size, id: None });
    Some(diff_engine::FileDiff::TooLarge {
        old: side(old),
        new: side(new),
        // Unread, it is not known to be an image, and past this it is past the text limit.
        limit,
    })
}

/// A gitlink has no content on either side, nor has a missing path: this tells them apart.
fn pointer_diff(
    handle: &git_engine::RepoHandle,
    spec: &git_engine::DiffSpec,
    path: &str,
) -> Result<diff_engine::FileDiff, git_engine::GitError> {
    match handle.submodule_pointer(spec, path)? {
        Some(pointer) => Ok(diff_engine::FileDiff::Submodule {
            recorded: pointer.recorded,
            previous: pointer.previous,
            checked_out: pointer.checked_out,
            in_index: pointer.in_index,
        }),
        None => Err(absent(path)),
    }
}

fn absent(path: &str) -> git_engine::GitError {
    git_engine::GitError::InvalidState(format!("{path} is absent from both sides of the diff"))
}

#[test]
fn preview_reads_image_sides_once() {
    let f = test_fixtures::linear(1).unwrap();
    let path = "image.png";
    use git_engine::probes::{
        Operation::{Blob, Disk},
        trace,
    };
    let old = b"\x89PNG\r\n\x1a\nold";
    let new = b"\x89PNG\r\n\x1a\nnew";
    std::fs::write(f.path().join(path), old).unwrap();
    f.git(&["add", path]).unwrap();
    std::fs::write(f.path().join(path), new).unwrap();
    let state = AppState::new();
    let repo = state.open_repository(f.path()).unwrap().repo;
    let spec = git_engine::DiffSpec::WorkTreeVsIndex;
    let ((diff, images), events) = trace(|| {
        state
            .diff_preview(repo, &spec, path, &Default::default())
            .unwrap()
    });
    let ((legacy, pair), before) = trace(|| {
        (
            state
                .diff_file(repo, &spec, path, &Default::default())
                .unwrap(),
            state.image_sides(repo, &spec, path).unwrap(),
        )
    });
    assert!(matches!(diff, diff_engine::FileDiff::Image { .. }));
    assert_eq!(
        serde_json::to_value(diff).unwrap(),
        serde_json::to_value(legacy).unwrap()
    );
    assert_eq!(images.unwrap(), pair);
    assert_eq!(
        pair,
        (
            Some(diff_engine::data_url("image/png", old)),
            Some(diff_engine::data_url("image/png", new))
        )
    );
    if !state.is_remote(repo) {
        assert_eq!(before, [Blob, Disk, Blob, Disk]);
        assert_eq!(events, [Blob, Disk]);
    }
}
