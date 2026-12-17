use super::*;
use regex::Regex;
use std::sync::LazyLock;

// Follow the desktop's changedFileKind ordering. In particular a lockfile
// inside tests/ is generated and remains visible, as does e.g. Latest.java.
fn is_test_path(path: &str) -> bool {
    static GENERATED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
        r"(?i)(^zz_generated\.|\.generated\.|\.gen\.|\.(g|freezed)\.dart$|\.pb\.(gw\.)?go$|",
        r"\.(pb|grpc)\.swift$|\.pb(grpc|enum|json|server)?\.dart$|_pb2(_grpc)?\.pyi?$|",
        r"_pb\.(js|ts|d\.ts)$|\.pb\.(cc|h)$|\.min\.(js|css)$|\.([cm]?js|jsx|d\.[cm]?ts|css)\.map$)"
    )).unwrap()
    });
    static TEST: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?i)(\.snap$|\.(mocks?|fixtures?|stubs?|fakes?|test|spec|e2e|eval|stories)\.[^.]+$|",
            r"\.((test|spec)-d|cy)\.[cm]?[jt]sx?$|_(tests?|spec)\.[^.]+$|^test_.+\.py$|",
            r"^tests\.py$|^conftest\.py$|^(vitest|jest)\.setup\.[^.]+$)"
        ))
        .unwrap()
    });
    static CASED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"^([Mm]ocks?|[Ff]ixtures?|[Ss]tubs?|[Ff]akes?)([-_.A-Z]|$)|",
            r"(Tests?|Spec)\.(java|kt|kts|scala|groovy|cs|php|swift|m)$"
        ))
        .unwrap()
    });

    let mut segments = path.rsplit('/');
    let name = segments.next().unwrap_or_default();
    if matches!(
        name.to_ascii_lowercase().as_str(),
        ".terraform.lock.hcl"
            | "bun.lock"
            | "bun.lockb"
            | "cargo.lock"
            | "composer.lock"
            | "deno.lock"
            | "flake.lock"
            | "gemfile.lock"
            | "go.sum"
            | "gradle.lockfile"
            | "mix.lock"
            | "npm-shrinkwrap.json"
            | "package-lock.json"
            | "package.resolved"
            | "packages.lock.json"
            | "pdm.lock"
            | "pipfile.lock"
            | "pnpm-lock.yaml"
            | "podfile.lock"
            | "poetry.lock"
            | "pubspec.lock"
            | "uv.lock"
            | "yarn.lock"
    ) || GENERATED.is_match(name)
    {
        return false;
    }
    let mut in_tests = false;
    for dir in segments {
        match dir.to_ascii_lowercase().as_str() {
            "generated" | "__generated__" | "_generated" => return false,
            "__fixtures__" | "__mocks__" | "__snapshots__" | "fakes" | "fixture" | "fixtures"
            | "mock" | "mocks" | "stubs" | "testdata" | "__tests__" | "__test__" | "cypress"
            | "e2e" | "evals" | "spec" | "specs" | "test" | "tests" => in_tests = true,
            _ => {}
        }
    }
    in_tests || TEST.is_match(name) || CASED.is_match(name)
}

/// Filter the native file list only. Stats, syntax, search and comments
/// continue to use the complete patch. DiffFile clones share their buffers.
#[derive(Default)]
pub(super) struct FileFilter {
    pub tests: HashSet<SharedString>,
    pub hidden: bool,
    pub complete: Vec<DiffFile>,
    collapsed: HashSet<SharedString>,
}

impl FileFilter {
    pub fn new(files: &[DiffFile]) -> Self {
        Self {
            tests: files
                .iter()
                .filter(|f| is_test_path(f.path()))
                .map(|f| f.path().clone())
                .collect(),
            ..Self::default()
        }
    }

    pub fn visible(&self, path: &SharedString) -> bool {
        !self.hidden || !self.tests.contains(path)
    }

    pub fn exceptions(&self, state: &DiffState, default: bool) -> HashSet<SharedString> {
        let files = if self.hidden {
            &self.complete[..]
        } else {
            state.files()
        };
        files
            .iter()
            .map(DiffFile::path)
            .filter(|path| {
                let collapsed = if self.visible(path) {
                    state.is_file_collapsed(path)
                } else {
                    self.collapsed.contains(*path)
                };
                collapsed != default
            })
            .cloned()
            .collect()
    }

    pub fn apply(&mut self, mut files: Vec<DiffFile>) -> Vec<DiffFile> {
        if self.hidden {
            self.complete = files.clone();
            files.retain(|f| self.visible(f.path()));
        }
        files
    }

    pub fn set_hidden(&mut self, hide: bool, state: &mut DiffState, cx: &mut Context<DiffState>) {
        if hide == self.hidden || self.tests.is_empty() {
            return;
        }
        self.hidden = hide;
        if hide {
            self.collapsed = self
                .tests
                .iter()
                .filter(|p| state.is_file_collapsed(p))
                .cloned()
                .collect();
            let files = self.apply(state.files().to_vec());
            state.set_files(files, cx);
        } else {
            state.set_files(std::mem::take(&mut self.complete), cx);
            state.set_files_collapsed(std::mem::take(&mut self.collapsed), true, cx);
        }
    }
}

impl Workspace {
    pub(super) fn hide_test_files(&mut self, hide: bool, cx: &mut Context<Self>) {
        if let Some(dir) = self.client.recovery_dir.parent() {
            let flag = dir.join("diff-hide-tests");
            let saved = if hide {
                std::fs::write(&flag, [])
            } else {
                std::fs::remove_file(&flag).or_else(|e| {
                    if e.kind() == std::io::ErrorKind::NotFound {
                        Ok(())
                    } else {
                        Err(e)
                    }
                })
            };
            if let Err(e) = saved {
                self.toast = Some(format!("Could not save diff visibility. {e}"));
            }
        }
        let diff = &mut self.panel_state.diff;
        if let Some(entity) = &diff.state {
            entity.update(cx, |state, cx| diff.filter.set_hidden(hide, state, cx));
            diff.navigation.tree_focus.retain(entity.read(cx).files());
            diff.resolved_search = None;
            cx.notify();
        }
    }
}
