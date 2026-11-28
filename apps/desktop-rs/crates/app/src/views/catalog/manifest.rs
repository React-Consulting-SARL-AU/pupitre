use contract::schema::Manifest;
use serde::Deserialize;
use serde_json::Value;

/// The agent's `catalog` answer: drawn from a flat reading of each field, weighed by the contract's own `Manifest`.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct CatalogView {
    pub modules: Vec<Module>,
    pub presets: Vec<Preset>,
    #[serde(skip)]
    pub manifests: Vec<Manifest>,
}

impl CatalogView {
    /// Both readings of one answer, so the screen and the contract's validation never see two catalogues.
    pub fn read(answer: Value) -> Result<Self, serde_json::Error> {
        let manifests = serde_json::from_value(answer["modules"].clone())?;
        let mut view: Self = serde_json::from_value(answer)?;

        view.manifests = manifests;
        Ok(view)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct Resources {
    pub ram_mb: u64,
    pub disk_mb: u64,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Module {
    pub id: String,
    pub category: String,
    pub name: String,
    pub summary: String,
    #[serde(default)]
    pub requires: Vec<String>,
    #[serde(default)]
    pub conflicts: Vec<String>,
    #[serde(default)]
    pub resources: Resources,
    #[serde(default)]
    pub arch: Vec<String>,
    #[serde(default)]
    pub fields: Vec<FieldSpec>,
    #[serde(default)]
    pub mandatory: bool,
    #[serde(default)]
    pub connection: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Preset {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub modules: Vec<String>,
    #[serde(default)]
    pub choose_one: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Hint {
    pub text: String,
    #[serde(default)]
    pub url: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Text,
    Number,
    Select,
    Secret,
    Version,
    Versions,
    Boolean,
    List,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct FieldSpec {
    pub key: String,
    pub kind: String,
    pub label: String,
    #[serde(default)]
    pub help: Option<String>,
    #[serde(default)]
    pub hint: Option<Hint>,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub default: Option<Value>,
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default)]
    pub min: Option<i64>,
    #[serde(default)]
    pub max: Option<i64>,
    #[serde(default)]
    pub min_length: Option<usize>,
    #[serde(default)]
    pub max_length: Option<usize>,
    #[serde(default)]
    pub format: Option<String>,
    #[serde(default)]
    pub pattern: Option<String>,
    #[serde(default)]
    pub items: Option<String>,
    #[serde(default)]
    pub generate: bool,
    #[serde(default)]
    pub managed: bool,
}

impl FieldSpec {
    /// A kind a newer agent invented is drawn as text: it still gets a value the agent will judge.
    pub fn kind(&self) -> Kind {
        match self.kind.as_str() {
            "number" => Kind::Number,
            "select" => Kind::Select,
            "secret" => Kind::Secret,
            "version" => Kind::Version,
            "versions" => Kind::Versions,
            "boolean" => Kind::Boolean,
            "list" => Kind::List,
            _ => Kind::Text,
        }
    }

    pub fn secret_items(&self) -> bool {
        self.kind() == Kind::List && self.items.as_deref() == Some("secret")
    }

    pub fn carries_secret(&self) -> bool {
        self.kind() == Kind::Secret || self.secret_items()
    }
}

impl CatalogView {
    pub fn module(&self, id: &str) -> Option<&Module> {
        self.modules.iter().find(|module| module.id == id)
    }
}

impl Module {
    pub fn field(&self, key: &str) -> Option<&FieldSpec> {
        self.fields.iter().find(|field| field.key == key)
    }

    /// The vault empties once secrets are sent, so replaying such a module must ask again.
    pub fn carries_secret(&self) -> bool {
        self.fields
            .iter()
            .any(|field| !field.managed && field.carries_secret())
    }
}
