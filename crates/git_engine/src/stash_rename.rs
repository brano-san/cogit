use crate::{GitError, RepoHandle, Result, StashEntry};
use std::io::Write;
use std::process::Stdio;

impl RepoHandle {
    pub fn rename_stash(&self, oid: &str, message: &str) -> Result<()> {
        let message = message.trim();
        if message.is_empty() {
            return Err(GitError::InvalidState("an empty stash message".to_owned()));
        }
        let entries = self.stashes()?;
        let mut next = entries.clone();
        let target = next
            .iter_mut()
            .find(|e| e.oid == oid)
            .ok_or_else(crate::stash::gone)?;
        target.message = message.to_owned();
        self.restack(&entries, &next)
    }

    pub fn restore_stash(&self, dropped: &StashEntry) -> Result<()> {
        let entries = self.stashes()?;
        if entries.iter().any(|e| e.oid == dropped.oid) {
            return Err(crate::stash::gone());
        }
        let mut next = entries.clone();
        next.insert(next.len().min(dropped.index as usize), dropped.clone());
        self.restack(&entries, &next)
    }

    pub fn stash_drop(&self, oid: &str) -> Result<StashEntry> {
        let entries = self.stashes()?;
        let at = Self::unique_stash(&entries, oid)?;
        let mut next = entries.clone();
        let dropped = next.remove(at);
        self.restack(&entries, &next)?;
        Ok(dropped)
    }

    pub(crate) fn unique_stash(entries: &[StashEntry], oid: &str) -> Result<usize> {
        let mut matches = entries.iter().enumerate().filter(|(_, e)| e.oid == oid);
        let (at, _) = matches.next().ok_or_else(crate::stash::gone)?;
        if matches.next().is_some() {
            return Err(GitError::InvalidState("This stash occurs more than once. Choose the exact entry in Git before removing it.".into()));
        }
        Ok(at)
    }

    fn restack(&self, entries: &[StashEntry], next: &[StashEntry]) -> Result<()> {
        if next.windows(2).any(|pair| pair[0].oid == pair[1].oid)
            || next
                .iter()
                .any(|e| e.message.is_empty() || e.message.contains(['\n', '\r', '\0', '\u{fffd}']))
        {
            return Err(GitError::InvalidState(
                "Git cannot safely store this stash list without changing entries.".into(),
            ));
        }
        let mut nonce = [0u8; 16];
        getrandom::fill(&mut nonce).map_err(|err| GitError::Io(err.to_string()))?;
        let prefix = format!("refs/cogit/restack/{:032x}", u128::from_le_bytes(nonce));
        let pins: Vec<_> = entries
            .iter()
            .enumerate()
            .map(|(i, e)| (format!("{prefix}/{i}"), &e.oid))
            .collect();
        let changes = |verb: &str| {
            pins.iter()
                .map(|(name, oid)| format!("{verb} {name} {oid}\n"))
                .collect::<String>()
        };
        let mut committing = false;
        let result = (|| {
            if let Some(top) = entries.first() {
                self.take_stash_list(
                    entries,
                    &top.oid,
                    &prefix,
                    &changes("create"),
                    &mut committing,
                )?;
            }
            let mut first_error = None;
            for e in next.iter().rev() {
                if let Err(err) =
                    self.write_git(&["stash", "store", "--message", &e.message, &e.oid])
                {
                    tracing::error!(error = ?err, oid = %e.oid, %prefix, "could not restore stash entry");
                    first_error.get_or_insert(err);
                }
            }
            if let Some(err) = first_error {
                return Err(err);
            }
            let now = self.stashes()?;
            if !now
                .iter()
                .map(|e| (&e.oid, &e.message))
                .eq(next.iter().map(|e| (&e.oid, &e.message)))
            {
                return Err(GitError::InvalidState(
"The stash list changed during the operation. Refresh Stashes before continuing.".into(),
));
            }
            Ok(())
        })();
        if let Err(err) = result {
            if !committing {
                return Err(err);
            }
            let note = format!("Original stash entries are saved under {prefix}.");
            tracing::error!(?err, %note, "stash list update failed");
            return Err(err.with_recovery(&note));
        }
        if !pins.is_empty()
            && let Err(err) =
                self.write_git_fed(&["update-ref", "--stdin"], changes("delete").as_bytes())
        {
            tracing::error!(?err, %prefix, "stash recovery refs retained");
        }
        Ok(())
    }

    fn take_stash_list(
        &self,
        entries: &[StashEntry],
        top: &str,
        prefix: &str,
        create: &str,
        committing: &mut bool,
    ) -> Result<()> {
        let args = ["update-ref", "--no-deref", "--stdin"];
        let started = std::time::Instant::now();
        let mut process = self.git_process(false);
        process
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = crate::children::spawn(&mut process).map_err(crate::runner::not_started)?;
        let mut decision = Err(crate::stash::gone());
        if let Some(pipe) = child.stdin.as_mut()
            && let Err(err) = writeln!(pipe, "start\n{create}delete refs/stash {top}\nprepare")
        {
            decision = Err(err.into());
            child.stdin = None;
        }
        let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
        let mut completion = crate::children::collect_interactive(child, |error, chunk, input| {
            if error {
                stderr.extend_from_slice(chunk);
                return;
            }
            stdout.extend_from_slice(chunk);
            if (stdout.ends_with(b"prepare: ok\n") || stdout.ends_with(b"prepare: ok\r\n"))
                && let Some(mut pipe) = input.take()
            {
                decision = self.verify_stash_list(entries);
                let end = if decision.is_ok() {
                    *committing = true;
                    "commit"
                } else {
                    "abort"
                };
                if let Err(err) = writeln!(pipe, "{end}") {
                    decision = Err(err.into());
                }
            }
        })?;
        let command = crate::runner::redact_command(&args);
        let sent = *committing && decision.is_ok();
        let acknowledged = stdout.ends_with(b"commit: ok\n") || stdout.ends_with(b"commit: ok\r\n");
        let confirmed = sent
            && completion.status.success()
            && (acknowledged || {
                completion
                    .errors
                    .push_str("\nIncomplete stdout: missing commit acknowledgment.");
                matches!(self.repo.try_find_reference("refs/stash"), Ok(None))
                    && entries.iter().enumerate().all(|(i, entry)| {
                        self.repo
                            .find_reference(format!("{prefix}/{i}").as_str())
                            .is_ok_and(|r| r.try_id().is_some_and(|id| id == entry.oid))
                    })
            });
        let usage = if confirmed {
            crate::runner::OutputUse::Status
        } else {
            crate::runner::OutputUse::Data
        };
        let result = crate::runner::process_record(
            self.root(),
            self.journal(),
            &command,
            started,
            usage,
            completion.output(stdout, stderr),
        )?;
        self.journal_entry(result.clone());
        if result.exit_code != Some(0) {
            return Err(result.into());
        }
        decision
    }

    fn verify_stash_list(&self, expected: &[StashEntry]) -> Result<()> {
        let reference = self
            .repo
            .find_reference("refs/stash")
            .map_err(|_| crate::stash::gone())?;
        if reference.try_id().is_none() {
            return Err(crate::stash::gone());
        }
        let mut log = reference.log_iter();
        let mut lines = log
            .rev()
            .map_err(|err| GitError::Io(err.to_string()))?
            .ok_or_else(crate::stash::gone)?;
        for entry in expected {
            let line = lines
                .next()
                .ok_or_else(crate::stash::gone)?
                .map_err(|_| crate::stash::gone())?;
            if !gix::ObjectId::from_hex(entry.oid.as_bytes()).is_ok_and(|id| id == line.new_oid)
                || line.message != gix::bstr::BStr::new(entry.message.as_bytes())
            {
                return Err(crate::stash::gone());
            }
        }
        if lines.next().is_some() {
            return Err(crate::stash::gone());
        }
        Ok(())
    }
}

#[test]
fn int_restacks_journal_incomplete_update_ref() {
    let f = test_fixtures::with_stashes(2).unwrap();
    let (send, receive) = std::sync::mpsc::channel();
    let repo = RepoHandle::open(f.path())
        .unwrap()
        .with_journal(std::sync::Arc::new(move |out| send.send(out).unwrap()));
    let before = repo.stashes().unwrap();
    crate::children::fail_pipe_for(&["update-ref", "--no-deref", "--stdin"], true);
    let dropped = repo.stash_drop(&before[0].oid).unwrap();
    let live = repo.stashes().unwrap();
    assert_eq!(live.len(), 1);
    assert_eq!(live[0].oid, before[1].oid);
    let warnings: Vec<_> = receive
        .try_iter()
        .filter(|r| r.severity == crate::Severity::Warning)
        .collect();
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].summary.contains("Incomplete stderr"));
    assert!(warnings[0].stdout.contains("commit: ok"));
    repo.restore_stash(&dropped).unwrap();
    assert_eq!(repo.stashes().unwrap(), before);
    assert!(
        f.git(&["for-each-ref", "refs/cogit/restack"])
            .unwrap()
            .is_empty()
    );
}

#[test]
fn int_restack_lost_commit_ack() {
    let f = test_fixtures::with_stashes(2).unwrap();
    let repo = RepoHandle::open(f.path()).unwrap();
    let before = repo.stashes().unwrap();
    crate::children::LOSE_COMMIT.set(true);
    let dropped = repo.stash_drop(&before[0].oid).unwrap();
    assert_eq!(repo.stashes().unwrap()[0].oid, before[1].oid);
    repo.restore_stash(&dropped).unwrap();
    assert_eq!(repo.stashes().unwrap(), before);
}

#[test]
fn int_lost_prepare_releases_locks() {
    let f = test_fixtures::with_stashes(2).unwrap();
    let repo = RepoHandle::open(f.path()).unwrap();
    let before = repo.stashes().unwrap();
    let root = f.path().to_owned();
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let repo = RepoHandle::open(&root).unwrap();
        let entries = repo.stashes().unwrap();
        crate::children::LOSE_PREPARE.set(true);
        send.send(repo.restack(&entries, &entries)).unwrap();
    });
    let GitError::Command(err) = receive
        .recv_timeout(std::time::Duration::from_secs(5))
        .unwrap()
        .unwrap_err()
    else {
        panic!()
    };
    assert!(err.stderr.contains("lost prepare"));
    assert_eq!(repo.stashes().unwrap(), before);
    assert!(
        f.git(&["for-each-ref", "refs/cogit/restack"])
            .unwrap()
            .is_empty()
    );
    repo.rename_stash(&before[0].oid, "after abort").unwrap();
}

#[test]
fn restack_does_not_remove_a_concurrent_push() {
    let f = test_fixtures::with_stashes(2).unwrap();
    let repo = RepoHandle::open(f.path()).unwrap();
    let before = repo.stashes().unwrap();
    f.write_file("concurrent", "local").unwrap();
    f.git(&["stash", "push", "-u", "-m", "external"]).unwrap();
    let current = repo.stashes().unwrap();
    assert_eq!(current.len(), 3);
    assert!(repo.restack(&before, &before).is_err());
    assert_eq!(repo.stashes().unwrap(), current);
    assert!(
        f.git(&["for-each-ref", "refs/cogit/restack"])
            .unwrap()
            .is_empty()
    );
}

#[test]
fn concurrent_store_after_the_transaction_survives_restack() {
    let f = test_fixtures::with_stashes(2).unwrap();
    let repo = RepoHandle::open(f.path()).unwrap();
    let root = f.path().to_owned();
    let before = repo.stashes().unwrap();
    f.write_file("concurrent", "local").unwrap();
    let repo = repo.with_journal(std::sync::Arc::new(move |output: crate::GitOutput| {
        if output.command.contains("update-ref --no-deref --stdin") && output.exit_code == Some(0) {
            assert!(
                test_fixtures::git_command_in(&root)
                    .args(["stash", "push", "-u", "-m", "external"])
                    .output()
                    .unwrap()
                    .status
                    .success()
            );
        }
    }));
    let err = repo.rename_stash(&before[1].oid, "changed").unwrap_err();
    assert!(err.to_string().contains("refs/cogit/restack/"));
    let after = repo.stashes().unwrap();
    assert_eq!(after.len(), 3);
    assert!(after.iter().any(|entry| entry.message.contains("external")));
    assert!(
        before
            .iter()
            .all(|old| after.iter().any(|entry| entry.oid == old.oid))
    );
}

#[test]
fn same_top_does_not_hide_an_intervening_stash() {
    let f = test_fixtures::with_stashes(2).unwrap();
    let repo = RepoHandle::open(f.path()).unwrap();
    let before = repo.stashes().unwrap();
    f.write_file("concurrent", "local").unwrap();
    f.git(&["stash", "push", "-u", "-m", "external"]).unwrap();
    f.git(&["stash", "store", "-m", &before[0].message, &before[0].oid])
        .unwrap();
    let changed = repo.stashes().unwrap();
    assert_eq!(changed[0].oid, before[0].oid);
    assert_eq!(changed.len(), 4);
    assert!(repo.restack(&before, &before).is_err());
    assert_eq!(repo.stashes().unwrap(), changed);
}

#[test]
fn pop_uses_entry_after_intervening_push() {
    let f = test_fixtures::with_stashes(2).unwrap();
    let repo = RepoHandle::open(f.path()).unwrap();
    let first = repo.stashes().unwrap()[0].clone();
    let root = f.path().to_owned();
    let repo = repo.with_journal(std::sync::Arc::new(move |entry| {
        if entry.command.contains("stash apply") {
            std::fs::write(root.join("other"), "new").unwrap();
            assert!(
                test_fixtures::git_command_in(&root)
                    .args(["stash", "push", "-u", "-m", "external", "--", "other"])
                    .output()
                    .unwrap()
                    .status
                    .success()
            );
        }
    }));
    let dropped = repo.stash_pop(&first.oid, false).unwrap();
    assert_eq!(dropped.index, 1);
    repo.restore_stash(&dropped).unwrap();
    let after = repo.stashes().unwrap();
    assert!(after[0].message.contains("external"));
    assert_eq!(
        (&after[1].oid, &after[1].message),
        (&first.oid, &first.message)
    );
}

#[test]
fn a_store_that_fails_does_not_leave_the_rest_out() {
    let f = test_fixtures::with_stashes(3).unwrap();
    let repo = RepoHandle::open(f.path()).unwrap();
    let before = repo.stashes().unwrap();
    let mut next = before.clone();
    next[1].oid = "0".repeat(before[1].oid.len());
    let err = repo.restack(&before, &next).unwrap_err();
    let GitError::Command(command) = err else {
        panic!("{err:?}")
    };
    assert!(command.summary.contains("refs/cogit/restack/"));
    assert!(command.command.contains("stash store"));
    assert!(!command.stderr.is_empty());
    let listed = repo.stashes().unwrap();
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0].oid, before[0].oid);
    assert_eq!(listed[1].oid, before[2].oid);
    let pinned = f
        .git(&[
            "for-each-ref",
            "--format=%(objectname)",
            "refs/cogit/restack",
        ])
        .unwrap();
    for entry in before {
        assert!(pinned.lines().any(|oid| oid == entry.oid));
    }
}
