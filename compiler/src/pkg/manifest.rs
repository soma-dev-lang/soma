use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

/// soma.toml — the project manifest
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)] // `[verfy]` silently dropped every property
pub struct Manifest {
    /// Optional: a soma.toml that only configures `[verify]` or `[agent]`
    /// is a perfectly good manifest. (It used to be required, and a
    /// manifest without it failed to parse — silently — so its `[verify]`
    /// properties were never checked and `mock` never applied.)
    #[serde(default)]
    pub package: PackageInfo,
    #[serde(default)]
    pub dependencies: HashMap<String, Dependency>,
    /// Peer connections for the signal bus
    #[serde(default)]
    pub peers: HashMap<String, String>,
    /// Verification properties
    #[serde(default)]
    pub verify: VerifyConfig,
    /// The laws the program is under (RFC 0002): `[law] files = ["lois/sanctions.law"]`
    #[serde(default)]
    pub law: LawConfig,
    /// The modules (RFC 0008): `[modules] rules = 50` — the reading budget of a law
    #[serde(default, skip_serializing_if = "ModulesConfig::is_empty")]
    pub modules: ModulesConfig,
    /// Compute configuration
    #[serde(default)]
    pub compute: ComputeConfig,
    /// Cluster configuration for distributed execution
    #[serde(default)]
    pub cluster: ClusterConfig,
    /// Agent LLM configuration (default for all agents)
    #[serde(default)]
    pub agent: AgentConfig,
    /// Named model definitions: [models.opus], [models.gemma], etc.
    #[serde(default)]
    pub models: HashMap<String, AgentConfig>,
    /// `[bus] accept = ["paid"]`: events another process may send this one
    /// (besides the events this program emits itself)
    #[serde(default)]
    pub bus: BusConfig,
    /// 3.0: `[tools.<name>]` — servers an external `tool` is bound to
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub tools: HashMap<String, ToolServer>,
}

/// `[tools.docs] mcp = "https://docs.example/mcp"` or
/// `[tools.pets] openapi = "petstore.json"`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolServer {
    /// A Model Context Protocol server (Streamable HTTP endpoint).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mcp: Option<String>,
    /// An OpenAPI 3 document (JSON): a file beside soma.toml, or a URL.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub openapi: Option<String>,
    /// OpenAPI: where the operations are served (default: the document's first server).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    /// The environment variable holding a bearer token for the server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_env: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)] // `modle = "x"` was accepted and ignored
pub struct AgentConfig {
    /// LLM provider: "openai", "ollama", "anthropic", or custom URL
    #[serde(default)]
    pub provider: String,
    /// Model name (e.g., "gpt-4o-mini", "gemma3:12b", "claude-sonnet-4-20250514")
    #[serde(default)]
    pub model: String,
    /// Full API URL (overrides provider). For ollama: http://localhost:11434/v1/chat/completions
    #[serde(default)]
    pub url: String,
    /// API key — prefer env vars over putting this in soma.toml:
    ///   ANTHROPIC_API_KEY, OPENAI_API_KEY, or SOMA_LLM_KEY
    /// Only use this field for local testing. Never commit keys to git.
    #[serde(default)]
    pub key: String,
    /// Max retries on rate limit / transient errors
    #[serde(default = "default_retries")]
    pub retries: usize,
    /// Mock mode: "echo", "fixed:response text" (for testing)
    #[serde(default)]
    pub mock: String,
    /// RFC 0009: the budget of each shaped output, in estimated tokens
    /// (`budget = { next = 200, brief = 3000 }`)
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub budget: HashMap<String, usize>,
    /// RFC 0009: `journal = false` turns `.soma/journal.jsonl` off
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub journal: Option<bool>,
    /// V1.6: capabilities this model is known to satisfy.
    /// Examples: "json_mode", "tools", "vision", "long_context", "structured_output".
    /// `soma check` refuses to build if a `think(..., map("requires", [...]))`
    /// in this cell asks for a capability missing from this list.
    #[serde(default)]
    pub capabilities: Vec<String>,
    /// Provider rate limits shared by every think() of the process (a
    /// horde's workers included): requests and tokens per minute; 0 = none.
    #[serde(default)]
    pub rpm: u64,
    #[serde(default)]
    pub tpm: u64,
}

fn default_retries() -> usize { 3 }

impl Default for AgentConfig {
    fn default() -> Self {
        Self {
            budget: HashMap::new(),
            journal: None,
            provider: String::new(),
            model: String::new(),
            url: String::new(),
            key: String::new(),
            retries: 3,
            mock: String::new(),
            capabilities: Vec::new(),
            rpm: 0,
            tpm: 0,
        }
    }
}

impl AgentConfig {
    /// Resolve the full API URL from provider shorthand or explicit url
    pub fn resolve_url(&self) -> String {
        if !self.url.is_empty() {
            return self.url.clone();
        }
        match self.provider.as_str() {
            "ollama" => "http://localhost:11434/v1/chat/completions".to_string(),
            "anthropic" => "https://api.anthropic.com/v1/messages".to_string(),
            _ => "https://api.openai.com/v1/chat/completions".to_string(),
        }
    }

    /// Resolve model name with sensible defaults per provider
    pub fn resolve_model(&self) -> String {
        if !self.model.is_empty() {
            return self.model.clone();
        }
        match self.provider.as_str() {
            "ollama" => "gemma3:12b".to_string(),
            "anthropic" => "claude-sonnet-4-20250514".to_string(),
            _ => "gpt-4o-mini".to_string(),
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)] // `threadz = 4` ran sequentially, silently
pub struct ComputeConfig {
    /// Backend: "threads", "spark", "ray", "gpu"
    #[serde(default = "default_compute_backend")]
    pub backend: String,
    /// Number of threads (for backend = "threads")
    #[serde(default)]
    pub threads: usize,
    /// Parallel handlers configuration
    #[serde(default)]
    pub parallel: ParallelConfig,
}

impl Default for ComputeConfig {
    fn default() -> Self {
        Self {
            backend: "sequential".to_string(),
            threads: 0,
            parallel: ParallelConfig::default(),
        }
    }
}

fn default_compute_backend() -> String { "sequential".to_string() }

/// The business rules the program is held to, written outside the code.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LawConfig {
    /// `.law` files, relative to soma.toml
    #[serde(default)]
    pub files: Vec<String>,
}

/// RFC 0008: what a reader of one law can hold. Past it, a warning — never an error.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModulesConfig {
    /// rules per law (absent: 50)
    #[serde(default)]
    pub rules: Option<usize>,
    /// estimated tokens of what `soma module` prints for one law (absent: not judged)
    #[serde(default)]
    pub reading_tokens: Option<usize>,
}

impl ModulesConfig {
    fn is_empty(&self) -> bool { self.rules.is_none() && self.reading_tokens.is_none() }
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)] // `seedz` left the node standalone while the
// operator believed it had joined the cluster
pub struct ClusterConfig {
    /// Seed node addresses for cluster discovery
    #[serde(default)]
    pub seeds: Vec<String>,
    /// Node ID for this instance (auto-generated if not set)
    #[serde(default)]
    pub node_id: Option<String>,
}

impl ClusterConfig {
    pub fn is_enabled(&self) -> bool {
        !self.seeds.is_empty()
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)] // `handlerz` parallelised nothing
pub struct ParallelConfig {
    /// Handler names to parallelize
    #[serde(default)]
    pub handlers: Vec<String>,
}

/// `eventually = []` under [verify] checked nothing and printed VERIFY OK
/// (an empty `always` even reads as "the machine is in no state", which is
/// false); `[verify.after.X]` and `[verify.before.X]` already refused theirs.
fn states_listed<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    let v = Vec::<String>::deserialize(d)?;
    if v.is_empty() {
        return Err(serde::de::Error::custom("an empty list names no state — it checks nothing: list the states (`[\"settled\"]`) or remove the key"));
    }
    Ok(v)
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)] // a typo'd property must not vanish silently
pub struct VerifyConfig {
    /// Cells these properties apply to. Empty = all cells in the package.
    /// Lets one soma.toml serve a directory of unrelated cells without
    /// imposing one cell's temporal properties on the others.
    #[serde(default)]
    pub cells: Vec<String>,
    /// Check for deadlocks
    #[serde(default)]
    pub deadlock_free: bool,
    /// States that must eventually be reached (OR semantics)
    #[serde(default, deserialize_with = "states_listed", skip_serializing_if = "Vec::is_empty")]
    pub eventually: Vec<String>,
    /// States that must never be reached
    #[serde(default, deserialize_with = "states_listed", skip_serializing_if = "Vec::is_empty")]
    pub never: Vec<String>,
    /// States that must always be reachable
    #[serde(default, deserialize_with = "states_listed", skip_serializing_if = "Vec::is_empty")]
    pub always: Vec<String>,
    /// After reaching state X, must eventually reach one of Y
    #[serde(default)]
    // declaration order: `verify` prints properties in the order the manifest
    // lists them (a HashMap shuffled them between two runs)
    pub after: indexmap::IndexMap<String, AfterConfig>,
    /// Precedence: `[verify.before.paid] requires = ["manager_approved"]` —
    /// every path to `paid` passes through one of the listed states.
    #[serde(default)]
    pub before: indexmap::IndexMap<String, BeforeConfig>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BeforeConfig {
    /// at least ONE of these states precedes the target
    #[serde(default)]
    pub requires: Vec<String>,
    /// EACH of these states precedes the target
    #[serde(default)]
    pub requires_all: Vec<String>,
    /// 3.0: the property is about the runs where this holds —
    /// `assuming = "amount > 500"` leaves out the edges whose guard cannot
    /// hold then
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assuming: Option<String>,
    /// `while = ["Visit.open"]`: the target is entered only while the other
    /// machine IS in one of these states (the present, where `requires` is
    /// the past). Several machines may be named: each must be in one of its own.
    #[serde(default, rename = "while", skip_serializing_if = "Vec::is_empty")]
    pub while_in: Vec<String>,
    /// `via = "Ordo.consult_of"`: the states required are those of the
    /// instance the target's instance NAMES in that slot (the consultation a
    /// prescription names), not of an instance with the same id. The slot
    /// must be written once per entry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via: Option<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AfterConfig {
    #[serde(default)]
    pub eventually: Vec<String>,
    #[serde(default)]
    pub never: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)] // `entri` fell back to main.cell, silently
pub struct PackageInfo {
    #[serde(default)]
    pub name: String,
    #[serde(default = "default_version")]
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub author: String,
    #[serde(default = "default_entry")]
    pub entry: String,
    /// The language edition the program is written in ("2026", "2027").
    /// Absent: "2026", the edition every program before 3.0 was written in.
    /// Breaking changes land only in a new edition.
    #[serde(default)]
    pub edition: Option<String>,
}

/// The editions this toolchain compiles, oldest first.
pub const EDITIONS: &[&str] = &["2026", "2027", "2028"];
/// The edition of a program whose soma.toml names none.
pub const DEFAULT_EDITION: &str = "2026";
/// The edition `soma init` writes.
pub const CURRENT_EDITION: &str = "2027";

impl Manifest {
    /// The program's edition (SOMA_EDITION overrides soma.toml, for trying
    /// a program under the next edition without editing it).
    pub fn edition_of(manifest: Option<&Manifest>) -> String {
        if let Ok(e) = std::env::var("SOMA_EDITION") {
            if EDITIONS.contains(&e.as_str()) { return e; }
        }
        manifest.and_then(|m| m.package.edition.clone()).unwrap_or_else(|| DEFAULT_EDITION.to_string())
    }
}

impl Default for PackageInfo {
    fn default() -> Self {
        Self {
            name: String::new(),
            version: default_version(),
            description: String::new(),
            author: String::new(),
            entry: default_entry(),
            edition: None,
        }
    }
}

fn default_version() -> String { "0.1.0".to_string() }
fn default_entry() -> String { "main.cell".to_string() }

/// A dependency declaration
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Dependency {
    /// Simple version: `auth = "0.1"`
    Version(String),
    /// Full spec: `auth = { git = "https://...", version = "0.1" }`
    Full(DependencySpec),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)] // `pathh = "./lib"` was resolved through the
// registry by name instead of from the path
pub struct DependencySpec {
    #[serde(default)]
    pub git: Option<String>,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub branch: Option<String>,
    /// Subdirectory within the git repo holding the package (so a
    /// monorepo can host many packages). Default: the repo root.
    #[serde(default)]
    pub subdir: Option<String>,
}

impl Dependency {
    pub fn git_url(&self) -> Option<&str> {
        match self {
            Dependency::Version(_) => None,
            Dependency::Full(spec) => spec.git.as_deref(),
        }
    }

    pub fn local_path(&self) -> Option<&str> {
        match self {
            Dependency::Version(_) => None,
            Dependency::Full(spec) => spec.path.as_deref(),
        }
    }

    pub fn subdir(&self) -> Option<&str> {
        match self {
            Dependency::Version(_) => None,
            Dependency::Full(spec) => spec.subdir.as_deref(),
        }
    }

    pub fn branch(&self) -> Option<&str> {
        match self {
            Dependency::Version(_) => None,
            Dependency::Full(spec) => spec.branch.as_deref(),
        }
    }

    pub fn version_str(&self) -> &str {
        match self {
            Dependency::Version(v) => v,
            Dependency::Full(spec) => spec.version.as_deref().unwrap_or("*"),
        }
    }
}

/// The package registry base URL. Override with the SOMA_REGISTRY env
/// var; defaults to the sparse index hosted on soma-lang.dev.
pub fn registry_url() -> String {
    std::env::var("SOMA_REGISTRY")
        .unwrap_or_else(|_| "https://soma-lang.dev/repo".to_string())
}

impl Manifest {
    /// Load manifest from a soma.toml file
    pub fn load(path: &Path) -> Result<Self, String> {
        let content = std::fs::read_to_string(path)
            .map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
        toml::from_str(&content)
            .map_err(|e| format!("invalid soma.toml: {}", e))
    }

    /// Save manifest to a file
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let content = toml::to_string_pretty(self)
            .map_err(|e| format!("cannot serialize manifest: {}", e))?;
        std::fs::write(path, content)
            .map_err(|e| format!("cannot write {}: {}", path.display(), e))
    }

    /// Create a new default manifest
    pub fn new(name: &str) -> Self {
        Self {
            package: PackageInfo {
                name: name.to_string(),
                version: "0.1.0".to_string(),
                description: String::new(),
                author: String::new(),
                // new projects: app.cell, the name the docs use. A manifest
                // without `entry` still defaults to main.cell (default_entry).
                entry: "app.cell".to_string(),
                // a new project is written in the current edition
                edition: Some(CURRENT_EDITION.to_string()),
            },
            law: LawConfig::default(),
            modules: ModulesConfig::default(),
            dependencies: HashMap::new(),
            tools: HashMap::new(),
            peers: HashMap::new(),
            verify: VerifyConfig::default(),
            compute: ComputeConfig::default(),
            cluster: ClusterConfig::default(),
            agent: AgentConfig::default(),
            models: HashMap::new(),
            bus: BusConfig::default(),
        }
    }
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BusConfig {
    #[serde(default)]
    pub accept: Vec<String>,
}
