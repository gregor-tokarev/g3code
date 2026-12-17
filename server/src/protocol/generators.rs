use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GeneratorService {
    OpenAI,
    OpenRouter,
    Anthropic,
    Custom,
}

impl GeneratorService {
    pub fn endpoint(self) -> &'static str {
        match self {
            Self::OpenAI => "https://api.openai.com/v1",
            Self::OpenRouter => "https://openrouter.ai/api/v1",
            Self::Anthropic => "https://api.anthropic.com/v1",
            Self::Custom => "",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::OpenAI => "OpenAI",
            Self::OpenRouter => "OpenRouter",
            Self::Anthropic => "Anthropic",
            Self::Custom => "Custom",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TextGenerator {
    pub id: Id,
    pub revision: Id,
    pub service: GeneratorService,
    pub name: String,
    pub endpoint: String,
    pub has_key: bool,
    pub enabled: bool,
    /// Kept outside the agent list, so it can never receive a coding prompt.
    pub catalog: Provider,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(transparent)]
pub struct GeneratorKey(pub String);
impl std::fmt::Debug for GeneratorKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("[redacted]")
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum GeneratorAction {
    Connect {
        service: GeneratorService,
        name: String,
        endpoint: String,
        key: Option<GeneratorKey>,
    },
    Enable(bool),
    Refresh,
    Test(String),
    Remove,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GeneratorRequest {
    pub id: Id,
    pub revision: Option<Id>,
    pub action: GeneratorAction,
}

impl TextGenerator {
    pub fn request(&self, action: GeneratorAction) -> GeneratorRequest {
        GeneratorRequest {
            id: self.id,
            revision: Some(self.revision),
            action,
        }
    }
}

impl Snapshot {
    pub fn generator(&self, provider: &str) -> Option<&TextGenerator> {
        self.generators.iter().find(|g| g.catalog.name == provider)
    }
}
