//! Background worker that parses and highlights off the UI thread.

use std::ops::Range;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;

use crate::{HighlightSpan, Language, Syntax, SyntaxError, TextEdit};

/// Result of a highlight request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HighlightResponse {
    /// Text revision the spans were computed for (see [`Syntax::revision`]). Responses for an
    /// older revision than the one the UI shows should be discarded.
    pub revision: u64,
    /// The requested byte range.
    pub range: Range<usize>,
    /// Highlighted spans inside `range`.
    pub spans: Vec<HighlightSpan>,
}

enum Command {
    SetText(String),
    Edit(TextEdit),
    Highlight {
        range: Range<usize>,
        reply: Sender<Result<HighlightResponse, SyntaxError>>,
    },
}

/// A [`Syntax`] running on its own thread.
///
/// Commands are processed strictly in order, so a highlight request always reflects every
/// text change sent before it. Dropping the worker stops the thread after the queued commands
/// have been processed.
#[derive(Debug)]
pub struct SyntaxWorker {
    sender: Option<Sender<Command>>,
    handle: Option<JoinHandle<()>>,
}

impl SyntaxWorker {
    /// Starts the worker thread for texts in `language`.
    ///
    /// # Errors
    /// Returns an error if the grammar or query cannot be loaded, or the thread cannot be spawned.
    pub fn spawn(language: Language) -> Result<Self, SyntaxError> {
        let mut syntax = Syntax::new(language)?;
        let (sender, receiver) = mpsc::channel::<Command>();
        let handle = std::thread::Builder::new()
            .name("phpr-syntax".to_owned())
            .spawn(move || run(&mut syntax, &receiver))
            .map_err(|_| SyntaxError::WorkerStopped)?;
        Ok(Self {
            sender: Some(sender),
            handle: Some(handle),
        })
    }

    /// Replaces the whole text.
    ///
    /// # Errors
    /// Returns [`SyntaxError::WorkerStopped`] if the worker thread has ended.
    pub fn set_text(&self, text: impl Into<String>) -> Result<(), SyntaxError> {
        self.send(Command::SetText(text.into()))
    }

    /// Applies an edit. An invalid edit is rejected by the worker and logged; the revision then
    /// does not advance.
    ///
    /// # Errors
    /// Returns [`SyntaxError::WorkerStopped`] if the worker thread has ended.
    pub fn edit(&self, edit: TextEdit) -> Result<(), SyntaxError> {
        self.send(Command::Edit(edit))
    }

    /// Requests the highlights of `range`; the answer arrives on the returned receiver.
    ///
    /// # Errors
    /// Returns [`SyntaxError::WorkerStopped`] if the worker thread has ended.
    pub fn request_highlights(
        &self,
        range: Range<usize>,
    ) -> Result<Receiver<Result<HighlightResponse, SyntaxError>>, SyntaxError> {
        let (reply, receiver) = mpsc::channel();
        self.send(Command::Highlight { range, reply })?;
        Ok(receiver)
    }

    fn send(&self, command: Command) -> Result<(), SyntaxError> {
        self.sender
            .as_ref()
            .ok_or(SyntaxError::WorkerStopped)?
            .send(command)
            .map_err(|_| SyntaxError::WorkerStopped)
    }
}

impl Drop for SyntaxWorker {
    fn drop(&mut self) {
        // Closing the channel ends the worker loop.
        self.sender.take();
        if let Some(handle) = self.handle.take()
            && handle.join().is_err()
        {
            tracing::error!("syntax worker thread panicked");
        }
    }
}

fn run(syntax: &mut Syntax, receiver: &Receiver<Command>) {
    for command in receiver {
        match command {
            Command::SetText(text) => {
                if let Err(err) = syntax.set_text(text) {
                    tracing::warn!(%err, "failed to parse text");
                }
            }
            Command::Edit(edit) => {
                if let Err(err) = syntax.edit(&edit) {
                    tracing::warn!(%err, ?edit, "rejected edit");
                }
            }
            Command::Highlight { range, reply } => {
                let response = syntax
                    .highlights(range.clone())
                    .map(|spans| HighlightResponse {
                        revision: syntax.revision(),
                        range,
                        spans,
                    });
                // The requester may have gone away; that is not an error.
                let _ = reply.send(response);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::HighlightGroup;

    fn wait(receiver: &Receiver<Result<HighlightResponse, SyntaxError>>) -> HighlightResponse {
        receiver
            .recv_timeout(Duration::from_secs(30))
            .unwrap()
            .unwrap()
    }

    #[test]
    fn highlights_after_set_text() {
        let worker = SyntaxWorker::spawn(Language::Php).unwrap();
        worker.set_text("<?php\nreturn 7;\n").unwrap();
        let response = wait(&worker.request_highlights(0..15).unwrap());
        assert_eq!(response.revision, 1);
        assert!(
            response
                .spans
                .iter()
                .any(|s| s.group == HighlightGroup::Keyword)
        );
        assert!(
            response
                .spans
                .iter()
                .any(|s| s.group == HighlightGroup::Number)
        );
    }

    #[test]
    fn request_sees_all_previous_edits() {
        let worker = SyntaxWorker::spawn(Language::Php).unwrap();
        worker.set_text("<?php\n$a = 1;\n").unwrap();
        worker
            .edit(TextEdit {
                start: 11,
                end: 12,
                new_text: "22".to_owned(),
            })
            .unwrap();
        worker
            .edit(TextEdit {
                start: 6,
                end: 6,
                new_text: "// c\n".to_owned(),
            })
            .unwrap();
        let response = wait(&worker.request_highlights(0..20).unwrap());
        assert_eq!(response.revision, 3);
        assert!(
            response
                .spans
                .iter()
                .any(|s| s.group == HighlightGroup::Comment)
        );
        let number = response
            .spans
            .iter()
            .find(|s| s.group == HighlightGroup::Number);
        assert_eq!(number.map(|s| s.range.len()), Some(2));
    }

    #[test]
    fn invalid_edit_is_rejected_and_revision_stays() {
        let worker = SyntaxWorker::spawn(Language::Php).unwrap();
        worker.set_text("<?php\n").unwrap();
        worker
            .edit(TextEdit {
                start: 0,
                end: 999,
                new_text: String::new(),
            })
            .unwrap();
        let response = wait(&worker.request_highlights(0..6).unwrap());
        assert_eq!(response.revision, 1);
    }

    #[test]
    fn invalid_range_is_reported() {
        let worker = SyntaxWorker::spawn(Language::Php).unwrap();
        worker.set_text("<?php\n").unwrap();
        let receiver = worker.request_highlights(0..99).unwrap();
        let result = receiver.recv_timeout(Duration::from_secs(30)).unwrap();
        assert!(matches!(result, Err(SyntaxError::InvalidRange { .. })));
    }

    #[test]
    fn drop_stops_the_thread() {
        let worker = SyntaxWorker::spawn(Language::Php).unwrap();
        worker.set_text("<?php\n").unwrap();
        drop(worker); // joins the thread; hangs the test if the loop never ends
    }
}
