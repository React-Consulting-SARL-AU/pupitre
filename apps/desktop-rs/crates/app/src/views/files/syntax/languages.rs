use std::sync::OnceLock;

use tree_sitter::{Language, Query};

use crate::views::files::paths::name_of;

/// The languages the editor colours, each on its own MIT-licensed tree-sitter grammar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lang {
    Bash,
    Css,
    Dockerfile,
    Env,
    Go,
    Html,
    Java,
    JavaScript,
    Json,
    Kotlin,
    Markdown,
    MarkdownInline,
    Php,
    Python,
    Rust,
    Sql,
    Toml,
    Tsx,
    TypeScript,
    Yaml,
}

const KOTLIN_HIGHLIGHTS: &str = include_str!("kotlin.scm");
/// tree-sitter-php leaves the page around `<?php … ?>` as `text`: it is HTML.
const PHP_PAGE_INJECTION: &str = "((text) @injection.content (#set! injection.language \"html\"))";

impl Lang {
    const ALL: [Self; 20] = [
        Self::Bash,
        Self::Css,
        Self::Dockerfile,
        Self::Env,
        Self::Go,
        Self::Html,
        Self::Java,
        Self::JavaScript,
        Self::Json,
        Self::Kotlin,
        Self::Markdown,
        Self::MarkdownInline,
        Self::Php,
        Self::Python,
        Self::Rust,
        Self::Sql,
        Self::Toml,
        Self::Tsx,
        Self::TypeScript,
        Self::Yaml,
    ];

    /// The name gpui-base's editor carries and hands back to the highlighter factory.
    pub fn name(self) -> &'static str {
        match self {
            Self::Bash => "bash",
            Self::Css => "css",
            Self::Dockerfile => "dockerfile",
            Self::Env => "env",
            Self::Go => "go",
            Self::Html => "html",
            Self::Java => "java",
            Self::JavaScript => "javascript",
            Self::Json => "json",
            Self::Kotlin => "kotlin",
            Self::Markdown => "markdown",
            Self::MarkdownInline => "markdown-inline",
            Self::Php => "php",
            Self::Python => "python",
            Self::Rust => "rust",
            Self::Sql => "sql",
            Self::Toml => "toml",
            Self::Tsx => "tsx",
            Self::TypeScript => "typescript",
            Self::Yaml => "yaml",
        }
    }

    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|lang| lang.name() == name)
    }

    /// The language an injection names: a query's `injection.language`, or a Markdown fence's info string.
    pub fn injected(name: &str) -> Option<Self> {
        let lower = name.trim().to_ascii_lowercase();

        match lower.as_str() {
            "markdown_inline" => Some(Self::MarkdownInline),
            "sh" | "shell" | "zsh" | "console" => Some(Self::Bash),
            "js" | "jsx" | "mjs" | "node" => Some(Self::JavaScript),
            "ts" => Some(Self::TypeScript),
            "py" => Some(Self::Python),
            "rs" => Some(Self::Rust),
            "kt" | "kts" => Some(Self::Kotlin),
            "yml" => Some(Self::Yaml),
            "md" => Some(Self::Markdown),
            "golang" => Some(Self::Go),
            "jsonc" => Some(Self::Json),
            "postgres" | "postgresql" | "mysql" | "sqlite" => Some(Self::Sql),
            "containerfile" | "docker" => Some(Self::Dockerfile),
            "dotenv" => Some(Self::Env),
            other => Self::named(other).filter(|lang| *lang != Self::MarkdownInline),
        }
    }

    /// As CodeMirror's `matchFilename`: whole names first, then the extension.
    pub fn of_path(path: &str) -> Option<Self> {
        let name = name_of(path);
        let lower = name.to_ascii_lowercase();

        let whole = match lower.as_str() {
            "dockerfile" | "containerfile" => Some(Self::Dockerfile),
            ".env" => Some(Self::Env),
            ".bashrc" | ".bash_profile" | ".zshrc" | ".zprofile" | ".profile" | "pkgbuild" => {
                Some(Self::Bash)
            }
            name if name.starts_with(".env.") => Some(Self::Env),
            name if name.starts_with("dockerfile.") => Some(Self::Dockerfile),
            _ => None,
        };

        if whole.is_some() {
            return whole;
        }

        let dot = lower.rfind('.').filter(|at| *at > 0)?;

        match &lower[dot + 1..] {
            "sh" | "bash" | "zsh" | "ksh" => Some(Self::Bash),
            "css" => Some(Self::Css),
            "dockerfile" | "containerfile" => Some(Self::Dockerfile),
            "env" => Some(Self::Env),
            "go" => Some(Self::Go),
            "html" | "htm" | "xhtml" => Some(Self::Html),
            "java" => Some(Self::Java),
            "js" | "mjs" | "cjs" | "jsx" => Some(Self::JavaScript),
            "json" | "jsonc" | "map" | "webmanifest" => Some(Self::Json),
            "kt" | "kts" => Some(Self::Kotlin),
            "md" | "markdown" | "mkd" => Some(Self::Markdown),
            "php" | "phtml" => Some(Self::Php),
            "py" | "pyw" | "pyi" => Some(Self::Python),
            "rs" => Some(Self::Rust),
            "sql" => Some(Self::Sql),
            "toml" => Some(Self::Toml),
            "tsx" => Some(Self::Tsx),
            "ts" | "mts" | "cts" => Some(Self::TypeScript),
            "yaml" | "yml" => Some(Self::Yaml),
            _ => None,
        }
    }

    pub fn language(self) -> Language {
        match self {
            Self::Bash | Self::Env => tree_sitter_bash::LANGUAGE.into(),
            Self::Css => tree_sitter_css::LANGUAGE.into(),
            Self::Dockerfile => tree_sitter_containerfile::LANGUAGE.into(),
            Self::Go => tree_sitter_go::LANGUAGE.into(),
            Self::Html => tree_sitter_html::LANGUAGE.into(),
            Self::Java => tree_sitter_java::LANGUAGE.into(),
            Self::JavaScript => tree_sitter_javascript::LANGUAGE.into(),
            Self::Json => tree_sitter_json::LANGUAGE.into(),
            Self::Kotlin => tree_sitter_kotlin_ng::LANGUAGE.into(),
            Self::Markdown => tree_sitter_md::LANGUAGE.into(),
            Self::MarkdownInline => tree_sitter_md::INLINE_LANGUAGE.into(),
            Self::Php => tree_sitter_php::LANGUAGE_PHP.into(),
            Self::Python => tree_sitter_python::LANGUAGE.into(),
            Self::Rust => tree_sitter_rust::LANGUAGE.into(),
            Self::Sql => tree_sitter_sequel::LANGUAGE.into(),
            Self::Toml => tree_sitter_toml_ng::LANGUAGE.into(),
            Self::Tsx => tree_sitter_typescript::LANGUAGE_TSX.into(),
            Self::TypeScript => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
            Self::Yaml => tree_sitter_yaml::LANGUAGE.into(),
        }
    }

    /// Go's and Rust's queries put the specific pattern first, as tree-sitter-highlight reads them; the others, last.
    pub fn later_pattern_wins(self) -> bool {
        !matches!(self, Self::Go | Self::Rust)
    }

    /// A grammar's own query comes after the one it extends, so its patterns win.
    fn highlights(self) -> String {
        let parts: &[&str] = match self {
            Self::Bash | Self::Env => &[tree_sitter_bash::HIGHLIGHT_QUERY],
            Self::Css => &[tree_sitter_css::HIGHLIGHTS_QUERY],
            Self::Dockerfile => &[tree_sitter_containerfile::HIGHLIGHTS_QUERY],
            Self::Go => &[tree_sitter_go::HIGHLIGHTS_QUERY],
            Self::Html => &[tree_sitter_html::HIGHLIGHTS_QUERY],
            Self::Java => &[tree_sitter_java::HIGHLIGHTS_QUERY],
            Self::JavaScript => &[
                tree_sitter_javascript::HIGHLIGHT_QUERY,
                tree_sitter_javascript::JSX_HIGHLIGHT_QUERY,
            ],
            Self::Json => &[tree_sitter_json::HIGHLIGHTS_QUERY],
            Self::Kotlin => &[KOTLIN_HIGHLIGHTS],
            Self::Markdown => &[tree_sitter_md::HIGHLIGHT_QUERY_BLOCK],
            Self::MarkdownInline => &[tree_sitter_md::HIGHLIGHT_QUERY_INLINE],
            Self::Php => &[tree_sitter_php::HIGHLIGHTS_QUERY],
            Self::Python => &[tree_sitter_python::HIGHLIGHTS_QUERY],
            Self::Rust => &[tree_sitter_rust::HIGHLIGHTS_QUERY],
            Self::Sql => &[tree_sitter_sequel::HIGHLIGHTS_QUERY],
            Self::Toml => &[tree_sitter_toml_ng::HIGHLIGHTS_QUERY],
            Self::Tsx => &[
                tree_sitter_javascript::HIGHLIGHT_QUERY,
                tree_sitter_javascript::JSX_HIGHLIGHT_QUERY,
                tree_sitter_typescript::HIGHLIGHTS_QUERY,
            ],
            Self::TypeScript => &[
                tree_sitter_javascript::HIGHLIGHT_QUERY,
                tree_sitter_typescript::HIGHLIGHTS_QUERY,
            ],
            Self::Yaml => &[tree_sitter_yaml::HIGHLIGHTS_QUERY],
        };

        parts.join("\n")
    }

    /// Compiled once per run, on the first file of the language.
    pub fn query(self) -> &'static Query {
        static QUERIES: [OnceLock<Query>; Lang::ALL.len()] =
            [const { OnceLock::new() }; Lang::ALL.len()];

        QUERIES[self as usize].get_or_init(|| {
            Query::new(&self.language(), &self.highlights())
                .unwrap_or_else(|error| panic!("{} highlights: {error}", self.name()))
        })
    }

    fn injection_source(self) -> Option<String> {
        match self {
            Self::Html => Some(tree_sitter_html::INJECTIONS_QUERY.to_owned()),
            Self::Markdown => Some(tree_sitter_md::INJECTION_QUERY_BLOCK.to_owned()),
            Self::Php => Some(format!(
                "{}\n{PHP_PAGE_INJECTION}",
                tree_sitter_php::INJECTIONS_QUERY
            )),
            _ => None,
        }
    }

    /// Where other grammars take over inside this one, in tree-sitter's `@injection.*` captures.
    pub fn injections(self) -> Option<&'static Query> {
        static QUERIES: [OnceLock<Option<Query>>; Lang::ALL.len()] =
            [const { OnceLock::new() }; Lang::ALL.len()];

        QUERIES[self as usize]
            .get_or_init(|| {
                self.injection_source().map(|source| {
                    Query::new(&self.language(), &source)
                        .unwrap_or_else(|error| panic!("{} injections: {error}", self.name()))
                })
            })
            .as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_grammar_takes_its_highlights() {
        for lang in Lang::ALL {
            assert!(
                lang.query().capture_names().len() > 1,
                "{} has no captures",
                lang.name()
            );
            assert_eq!(Lang::named(lang.name()), Some(lang));
            let _ = lang.injections();
        }

        assert!(Lang::Php.injections().is_some());
        assert!(Lang::Rust.injections().is_none());
    }

    #[test]
    fn a_fence_or_an_injection_names_its_language() {
        assert_eq!(Lang::injected("sh"), Some(Lang::Bash));
        assert_eq!(Lang::injected("TypeScript"), Some(Lang::TypeScript));
        assert_eq!(
            Lang::injected("markdown_inline"),
            Some(Lang::MarkdownInline)
        );
        assert_eq!(Lang::injected("phpdoc"), None);
        assert_eq!(Lang::injected("markdown-inline"), None);
    }

    #[test]
    fn a_file_is_known_by_its_name_or_its_extension() {
        assert_eq!(Lang::of_path("web/src/App.tsx"), Some(Lang::Tsx));
        assert_eq!(Lang::of_path("index.mjs"), Some(Lang::JavaScript));
        assert_eq!(Lang::of_path("deploy/Dockerfile"), Some(Lang::Dockerfile));
        assert_eq!(Lang::of_path("app/.env.production"), Some(Lang::Env));
        assert_eq!(Lang::of_path(".env"), Some(Lang::Env));
        assert_eq!(Lang::of_path("compose.YML"), Some(Lang::Yaml));
        assert_eq!(Lang::of_path("README.md"), Some(Lang::Markdown));
        assert_eq!(Lang::of_path("Cargo.lock"), None);
        assert_eq!(Lang::of_path(".gitignore"), None);
    }
}
