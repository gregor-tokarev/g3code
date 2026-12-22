// The editor, displayed rule and event dispatcher use the same expression tree.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::ui) enum Condition {
    Variable(String),
    Not(Box<Self>),
    Group { any: bool, children: Vec<Self> },
}

pub(in crate::ui) const VARIABLES: &[&str] = &[
    "terminalFocus",
    "terminalOpen",
    "previewOpen",
    "composerEmpty",
    "isWeb",
    "isDesktop",
    "true",
    "false",
    "composerFocus",
    "draftThreadRoute",
    "editableFocus",
    "isMac",
    "modelPickerOpen",
    "previewFocus",
    "rightPanelOpen",
    "turnRunning",
    "usagePageOpen",
];

pub(in crate::ui) fn default_condition(id: &str) -> &'static str {
    match id {
        "thread.stop" => {
            "!terminalFocus && !previewFocus && (!editableFocus || (composerFocus && composerEmpty))"
        }
        "composer.increaseEffort" | "composer.decreaseEffort" => {
            "!terminalFocus && !previewFocus && (!editableFocus || composerFocus)"
        }
        "thread.nextTab" | "thread.previousTab" => "isDesktop",
        "thread.editQueuedMessage" => "composerFocus",
        "thread.steerQueuedMessageAlternate" => {
            "(!terminalFocus && (!editableFocus || composerFocus)) && ((isMac || !composerFocus) || composerEmpty)"
        }
        "composer.sendAlternate" => "composerFocus && turnRunning",
        "composer.sendBackground" | "composer.sendBackgroundAlternate" => {
            "composerFocus && draftThreadRoute"
        }
        "composer.sendAndNewThread" => "composerFocus && !draftThreadRoute",
        "composer.sendAndNextThread" => "(composerFocus && !draftThreadRoute) && !turnRunning",
        "modelPicker.nextProvider" | "modelPicker.previousProvider" => "modelPickerOpen",
        s if s.starts_with("modelPicker.jump.") => "modelPickerOpen && isDesktop",
        "workspace.focusNextAlternate"
        | "workspace.focusPreviousAlternate"
        | "view.reopenClosed"
        | "thread.previous"
        | "thread.next"
        | "theme.editor"
        | "workspace.focusNext"
        | "workspace.focusPrevious"
        | "terminal.toggle"
        | "preview.toggle"
        | "sidebar.toggle"
        | "rightPanel.toggle"
        | "rightPanel.toggleMaximized"
        | "" => "",
        "rightPanel.new" => "rightPanelOpen && !terminalFocus",
        s if s.starts_with("thread.jump.") => "!modelPickerOpen && isDesktop",
        s if s.starts_with("preview.") => "previewFocus",
        "usage.period.month" | "usage.period.quarter" => "usagePageOpen && !isMac",
        "usage.period.monthMac" | "usage.period.quarterMac" => "usagePageOpen && isMac",
        s if s.starts_with("usage.") && s != "usage.open" => "usagePageOpen",
        "terminal.previousMac" | "terminal.nextMac" => "terminalFocus && isMac",
        "terminal.previous" | "terminal.next" => "terminalFocus && !isMac",
        s if s.starts_with("terminal.") => "terminalFocus",
        "chat.find" => "!terminalFocus && !previewFocus",
        "view.zoomIn" | "view.zoomInPlus" | "view.zoomOut" | "view.resetZoom" => {
            "!terminalFocus && !previewFocus"
        }
        "thread.undo" => "!terminalFocus && !editableFocus",
        _ => "!terminalFocus",
    }
}

impl Condition {
    pub(in crate::ui) fn parse(expression: &str) -> Result<Option<Self>, ()> {
        let mut parser = Parser {
            text: expression.trim(),
            nodes: 0,
        };
        if parser.text.is_empty() {
            return Ok(None);
        }
        let node = parser.or(0)?;
        if parser.text.trim().is_empty() {
            Ok(Some(node))
        } else {
            Err(())
        }
    }

    pub(in crate::ui) fn evaluate(&self, active: &impl Fn(&str) -> bool) -> bool {
        match self {
            Self::Variable(name) => active(name),
            Self::Not(expr) => !expr.evaluate(active),
            Self::Group {
                any: true,
                children,
            } => children.iter().any(|c| c.evaluate(active)),
            Self::Group {
                any: false,
                children,
            } => children.iter().all(|c| c.evaluate(active)),
        }
    }

    pub(in crate::ui) fn unknown(&self) -> bool {
        match self {
            Self::Variable(name) => !VARIABLES.contains(&name.as_str()),
            Self::Not(inner) => inner.unknown(),
            Self::Group { children, .. } => children.iter().any(Self::unknown),
        }
    }
    fn wrapped(&self) -> String {
        if matches!(self, Self::Group { .. }) {
            format!("({self})")
        } else {
            self.to_string()
        }
    }
}

impl std::fmt::Display for Condition {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Variable(name) => f.write_str(name),
            Self::Not(inner) => write!(f, "!{}", inner.wrapped()),
            Self::Group { any, children } => {
                let op = if *any { " || " } else { " && " };
                for _ in 2..children.len() {
                    f.write_str("(")?;
                }
                for (index, child) in children.iter().enumerate() {
                    if index != 0 {
                        f.write_str(op)?;
                    }
                    f.write_str(&child.wrapped())?;
                    if index != 0 && index + 1 < children.len() {
                        f.write_str(")")?;
                    }
                }
                Ok(())
            }
        }
    }
}

struct Parser<'a> {
    text: &'a str,
    nodes: usize,
}
impl Parser<'_> {
    fn take(&mut self, token: &str) -> bool {
        self.text = self.text.trim_start();
        match self.text.strip_prefix(token) {
            Some(rest) => {
                self.text = rest;
                true
            }
            None => false,
        }
    }
    fn or(&mut self, depth: usize) -> Result<Condition, ()> {
        self.sequence(depth, true)
    }
    fn sequence(&mut self, depth: usize, any: bool) -> Result<Condition, ()> {
        let mut children = vec![];
        loop {
            let term = if any {
                self.sequence(depth, false)?
            } else {
                self.atom(depth)?
            };
            match term {
                Condition::Group {
                    any: op,
                    children: parts,
                } if any == op => children.extend(parts),
                node => children.push(node),
            }
            if !self.take(if any { "||" } else { "&&" }) {
                break;
            }
        }
        if children.len() == 1 {
            return children.pop().ok_or(());
        }
        Ok(Condition::Group { any, children })
    }
    fn atom(&mut self, depth: usize) -> Result<Condition, ()> {
        self.nodes += 1;
        if depth >= 32 || self.nodes > 256 {
            return Err(());
        }
        if self.take("!") {
            return Ok(Condition::Not(Box::new(self.atom(depth + 1)?)));
        }
        if self.take("(") {
            let node = self.or(depth + 1)?;
            return self.take(")").then_some(node).ok_or(());
        }
        self.text = self.text.trim_start();
        let n = self
            .text
            .bytes()
            .take_while(|c| c.is_ascii_alphanumeric() || matches!(*c, b'_' | b'.' | b'-'))
            .count();
        if n == 0
            || !(self.text.as_bytes()[0].is_ascii_alphabetic() || self.text.as_bytes()[0] == b'_')
        {
            return Err(());
        }
        let (name, tail) = self.text.split_at(n);
        self.text = tail;
        Ok(Condition::Variable(name.into()))
    }
}
