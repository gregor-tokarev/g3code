//! Keep the terminal guard in the waiting client. A worker blocked in
//! read_line may outlive a question if another desktop answers first.
use super::*;
#[cfg(unix)]
use nix::sys::termios::{LocalFlags, SetArg, Termios, tcgetattr, tcsetattr};
use std::io::{self, IsTerminal};

pub(super) struct PromptInput {
    pub id: Id,
    #[cfg(unix)]
    previous: Option<Termios>,
}

impl PromptInput {
    pub fn show(q: &Question) -> Result<Self> {
        let private = matches!(q.input, Some(QuestionInput::Private));
        let hide = private && io::stdin().is_terminal();
        #[cfg(unix)]
        let previous = if hide {
            let state = tcgetattr(io::stdin())?;
            let mut quiet = state.clone();
            quiet
                .local_flags
                .remove(LocalFlags::ECHO | LocalFlags::ECHONL);
            tcsetattr(io::stdin(), SetArg::TCSANOW, &quiet)?;
            Some(state)
        } else {
            None
        };
        #[cfg(not(unix))]
        if hide {
            bail!("Please answer this private question in the desktop app.");
        }
        let input = Self {
            id: q.id,
            #[cfg(unix)]
            previous,
        };
        let form = q.form();
        if let Some(header) = form.map(|f| &f.header).filter(|h| !h.is_empty()) {
            eprintln!("{header}");
        }
        eprintln!("{}", q.prompt);
        for (i, choice) in q.choices.iter().enumerate() {
            if let Some(detail) = form
                .and_then(|f| f.descriptions.get(i))
                .filter(|d| !d.is_empty() && *d != choice)
            {
                eprintln!("  {choice} — {detail}");
            } else {
                eprintln!("  {choice}");
            }
        }
        if form.is_some_and(|f| f.multiple) {
            eprintln!("Separate multiple answers with commas.");
        }
        if let Some(initial) = form.map(|f| &f.initial).filter(|s| !s.is_empty()) {
            eprintln!("Current text\n{initial}");
        }
        if q.allows_empty() {
            eprintln!("Press Return to submit an empty answer.");
        }
        if hide {
            eprintln!("Private answer. Input is hidden.");
        }
        if q.literal_text {
            eprintln!(
                r"To enter a button name as text, put a backslash before it, for example \Cancel."
            );
        }
        Ok(input)
    }

    pub fn read(q: &Question) -> io::Result<Request> {
        let mut answer = String::new();
        let read = io::stdin().read_line(&mut answer)?;
        if read == 0 || answer.trim().is_empty() && !q.allows_empty() {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "No answer provided.",
            ));
        }
        // Spaces can be significant in an editor or private answer.
        if answer.ends_with('\n') {
            answer.pop();
            if answer.ends_with('\r') {
                answer.pop();
            }
        }
        if matches!(q.input, None | Some(QuestionInput::Choice)) {
            answer = answer.trim().to_owned();
        }
        if q.literal_text
            && let Some(value) = answer.strip_prefix('\\')
            && q.choices
                .iter()
                .any(|choice| value.trim_start_matches('\\') == choice)
        {
            return Ok(Request::AnswerText(q.thread, q.id, value.to_owned()));
        }
        Ok(Request::Answer(q.thread, q.id, answer))
    }
}

#[cfg(unix)]
impl Drop for PromptInput {
    fn drop(&mut self) {
        if let Some(state) = &self.previous {
            if tcsetattr(io::stdin(), SetArg::TCSANOW, state).is_err() {
                eprintln!("Could not restore terminal echo. Run stty echo to restore it.");
            } else {
                eprintln!();
            }
        }
    }
}
