use super::*;
use serde_json::Value;

#[derive(Clone, Serialize, Deserialize)]
pub enum WorkflowRequest {
    Configure {
        enabled: bool,
        keep: usize,
    },
    List,
    Read(String),
    Save {
        file: String,
        source: String,
        previous: Option<String>,
    },
    Delete {
        file: String,
        previous: String,
    },
    Start {
        workflow: String,
        key: String,
        payload: Value,
    },
    Cancel(Id, String),
    Resume(Id),
    Signal {
        run: Id,
        wait: String,
        value: Option<Value>,
    },
    Store {
        key: Option<String>,
        value: Option<Value>,
    },
}

impl Options {
    pub fn workflows_enabled(&self) -> bool {
        self.preferences
            .get("workflowsEnabled")
            .is_some_and(|x| x == "true")
    }
    pub fn workflow_keep(&self) -> usize {
        self.preferences
            .get("workflowSkippedRunsKept")
            .and_then(|x| x.parse().ok())
            .unwrap_or(500)
    }
}

#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct WorkflowPage {
    pub path: String,
    pub files: Vec<WorkflowFile>,
    pub runs: Vec<WorkflowRun>,
    pub problem: Option<String>,
}

#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct WorkflowFile {
    pub file: String,
    pub names: Vec<String>,
    pub error: Option<String>,
    pub revision: String,
}

#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct WorkflowRun {
    pub id: Id,
    pub workflow: String,
    pub version: u32,
    pub title: String,
    pub key: String,
    pub payload: Value,
    pub started: i64,
    pub updated: i64,
    pub status: String,
    pub steps: Vec<WorkflowStep>,
    pub reason: String,
    pub value: Value,
    pub attempts: usize,
    pub wake: Option<i64>,
    pub tags: Vec<String>,
    pub subject: Value,
}

impl WorkflowRun {
    pub fn open(&self) -> bool {
        matches!(
            self.status.as_str(),
            "running" | "queued" | "waiting" | "paused"
        )
    }
    pub fn asks(&self) -> Option<&WorkflowStep> {
        self.steps
            .last()
            .filter(|s| self.status == "waiting" && s.kind == "ask" && !s.done)
    }
}

#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct WorkflowStep {
    pub name: String,
    pub kind: String,
    pub started: i64,
    pub ended: i64,
    pub done: bool,
    pub value: Value,
    pub info: Value,
    pub withdrawn: bool,
}
