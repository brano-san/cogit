use crate::RepoHandle;
use gix::prelude::ReferenceExt;
use rayon::prelude::*;

impl RepoHandle {
    pub(crate) fn loose_or<'a, 'repo: 'a>(
        &'repo self,
        prefix: &str,
        standard: impl Iterator<Item = gix::Result<gix::Reference<'repo>>> + 'a,
    ) -> Box<dyn Iterator<Item = gix::Result<gix::Reference<'repo>>> + 'a> {
        match self.many_loose(prefix) {
            Some(refs) => Box::new(
                refs.into_iter()
                    .map(|reference| Ok(reference.attach(&self.repo))),
            ),
            None => Box::new(standard),
        }
    }

    fn many_loose(&self, prefix: &str) -> Option<Vec<gix::refs::Reference>> {
        let store = &self.repo.refs;
        if self.repo.namespace().is_some()
            || self.common_dir() != self.git_dir()
            || store.packed_refs_path().try_exists().ok()?
        {
            return None;
        }
        let mut folders = vec![prefix.to_owned()];
        let mut names = Vec::new();
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(self.common_dir().join(&folder)).ok()? {
                let entry = entry.ok()?;
                let part = entry.file_name().into_string().ok()?;
                if !part.is_ascii() || part.contains('\\') {
                    return None;
                }
                let name = format!("{folder}/{part}");
                let kind = entry.file_type().ok()?;
                if kind.is_dir() {
                    folders.push(name);
                } else if kind.is_file() {
                    names.push(name);
                } else {
                    return None;
                }
            }
        }
        if names.len() < 256 {
            return None;
        }
        names.sort_unstable();
        let refs = crate::graph_walk::read_pool()?.install(|| {
            names
                .par_iter()
                .map(|name| {
                    let reference = store
                        .find_loose(name.as_str())
                        .inspect_err(|err| {
                            tracing::debug!(?err, context = "parallel reference read")
                        })
                        .ok()?;
                    (reference.name.as_bstr() == name.as_bytes()).then(|| reference.into())
                })
                .collect::<Option<Vec<_>>>()
        })?;
        (!store.packed_refs_path().try_exists().ok()?).then_some(refs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parallel_loose_refs_match_gix_including_nested_and_symbolic_names() {
        let fixture = test_fixtures::branched().unwrap();
        let handle = RepoHandle::open(fixture.path()).unwrap();
        let dir = handle.common_dir().join("refs/tags");
        std::fs::create_dir_all(dir.join("nested")).unwrap();
        let id = fixture.oid("HEAD").unwrap();
        for n in 0..300 {
            std::fs::write(dir.join(format!("nested/v{n}")), &id).unwrap();
        }
        std::fs::write(dir.join("symbolic"), b"ref: refs/heads/main\n").unwrap();
        let platform = handle.repo.references().unwrap();
        let expected: Vec<_> = platform
            .tags()
            .unwrap()
            .map(|r| r.unwrap().detach())
            .collect();
        assert_eq!(handle.many_loose("refs/tags").unwrap(), expected);
        let tags = handle.tags().unwrap();
        std::fs::write(dir.join("broken"), b"invalid").unwrap();
        assert!(handle.many_loose("refs/tags").is_none());
        assert_eq!(handle.tags().unwrap(), tags);
        std::fs::remove_file(dir.join("broken")).unwrap();
        drop(platform);
        fixture.git(&["pack-refs", "--all"]).unwrap();
        assert!(handle.many_loose("refs/tags").is_none());
        assert_eq!(handle.tags().unwrap(), tags);
    }
}
