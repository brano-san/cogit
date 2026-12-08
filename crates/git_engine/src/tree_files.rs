use gix::bstr::{BStr, BString, ByteSlice, ByteVec};
use std::collections::VecDeque;
use std::ops::ControlFlow;

pub(crate) struct FileVisitor<F> {
    queued: VecDeque<BString>,
    path: BString,
    stopped: bool,
    on_file: F,
}

pub(crate) fn each_file<F>(tree: &gix::Tree<'_>, on_file: F) -> Result<(), String>
where
    F: FnMut(&BStr, &gix::objs::tree::EntryRef<'_>) -> ControlFlow<()>,
{
    let mut visitor = FileVisitor {
        queued: VecDeque::new(),
        path: BString::default(),
        stopped: false,
        on_file,
    };
    match tree.traverse().breadthfirst(&mut visitor) {
        Ok(()) => Ok(()),
        Err(_) if visitor.stopped => Ok(()),
        Err(err) => Err(err.to_string()),
    }
}

impl<F> FileVisitor<F> {
    fn push(&mut self, name: &BStr) {
        if name.is_empty() {
            return;
        }
        if !self.path.is_empty() {
            self.path.push(b'/');
        }
        self.path.push_str(name);
    }
}

impl<F> gix::traverse::tree::Visit for FileVisitor<F>
where
    F: FnMut(&BStr, &gix::objs::tree::EntryRef<'_>) -> ControlFlow<()>,
{
    fn pop_back_tracked_path_and_set_current(&mut self) {
        self.path = self.queued.pop_back().unwrap_or_default();
    }

    fn pop_front_tracked_path_and_set_current(&mut self) {
        self.path = self.queued.pop_front().unwrap_or_default();
    }

    fn push_back_tracked_path_component(&mut self, component: &BStr) {
        self.push(component);
        self.queued.push_back(self.path.clone());
    }

    fn push_path_component(&mut self, component: &BStr) {
        self.push(component);
    }

    fn pop_path_component(&mut self) {
        match self.path.rfind_byte(b'/') {
            Some(at) => self.path.truncate(at),
            None => self.path.clear(),
        }
    }

    fn visit_tree(
        &mut self,
        _: &gix::objs::tree::EntryRef<'_>,
    ) -> gix::traverse::tree::visit::Action {
        ControlFlow::Continue(true)
    }

    fn visit_nontree(
        &mut self,
        entry: &gix::objs::tree::EntryRef<'_>,
    ) -> gix::traverse::tree::visit::Action {
        match (self.on_file)(self.path.as_bstr(), entry) {
            ControlFlow::Continue(()) => ControlFlow::Continue(true),
            ControlFlow::Break(()) => {
                self.stopped = true;
                ControlFlow::Break(())
            }
        }
    }
}
