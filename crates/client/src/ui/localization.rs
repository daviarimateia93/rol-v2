//! A small Fluent subset for the client's first player-facing text (milestone 15, D10).
//! The application reads files at startup; here we only parse and validate strings.

use std::collections::{BTreeMap, BTreeSet};

pub const WINDOW_TITLE: &str = "window-title";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Language {
    #[default]
    English,
    BrazilianPortuguese,
}

impl Language {
    pub fn from_code(code: &str) -> Option<Self> {
        match code {
            "en" => Some(Self::English),
            "pt-BR" => Some(Self::BrazilianPortuguese),
            _ => None,
        }
    }

    fn file(self) -> &'static str {
        match self {
            Self::English => "en.ftl",
            Self::BrazilianPortuguese => "pt-BR.ftl",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Part {
    Text(String),
    Argument(String),
}

fn identifier(text: &str) -> bool {
    let mut bytes = text.bytes();
    bytes.next().is_some_and(|byte| byte.is_ascii_alphabetic())
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

fn parts(mut text: &str) -> Result<Vec<Part>, &'static str> {
    let mut result = Vec::new();
    while let Some((literal, rest)) = text.split_once('{') {
        if literal.contains('}') {
            return Err("unmatched closing brace");
        }
        if !literal.is_empty() {
            result.push(Part::Text(literal.to_owned()));
        }
        let (argument, tail) = rest.split_once('}').ok_or("unclosed argument")?;
        let name = argument
            .trim()
            .strip_prefix('$')
            .filter(|name| identifier(name))
            .ok_or("expected a Fluent variable such as { $name }")?;
        result.push(Part::Argument(name.to_owned()));
        text = tail;
    }
    if text.contains('}') {
        return Err("unmatched closing brace");
    }
    if !text.is_empty() {
        result.push(Part::Text(text.to_owned()));
    }
    Ok(result)
}

type Messages = BTreeMap<String, Vec<Part>>;

fn parse(language: Language, contents: &str) -> Result<Messages, String> {
    let mut messages = BTreeMap::new();
    for (index, line) in contents.lines().enumerate() {
        let line = line.trim_end();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let error = |reason| format!("{}:{}: {reason}", language.file(), index + 1);
        let (key, message) = line
            .split_once('=')
            .ok_or_else(|| error("expected key = value"))?;
        let (key, message) = (key.trim_end(), message.trim_start());
        if !identifier(key) || message.is_empty() {
            return Err(error("expected a message id and a nonempty value"));
        }
        let message = parts(message).map_err(error)?;
        if messages.insert(key.to_owned(), message).is_some() {
            return Err(format!(
                "{}:{}: duplicate key {key}",
                language.file(),
                index + 1
            ));
        }
    }
    Ok(messages)
}

fn parameters(parts: &[Part]) -> BTreeSet<&str> {
    parts
        .iter()
        .filter_map(|part| match part {
            Part::Argument(name) => Some(name.as_str()),
            Part::Text(_) => None,
        })
        .collect()
}

/// The two startup-validated catalogs. A message's id and argument names agree across languages.
pub struct Catalogs {
    english: Messages,
    portuguese: Messages,
}

impl Catalogs {
    pub fn parse(english: &str, portuguese: &str) -> Result<Self, String> {
        let english = parse(Language::English, english)?;
        let portuguese = parse(Language::BrazilianPortuguese, portuguese)?;
        for (key, original) in &english {
            let translation = portuguese
                .get(key)
                .ok_or_else(|| format!("pt-BR.ftl: missing key {key}"))?;
            if parameters(original) != parameters(translation) {
                return Err(format!(
                    "pt-BR.ftl: key {key} has different arguments than en.ftl"
                ));
            }
        }
        if let Some(key) = portuguese.keys().find(|key| !english.contains_key(*key)) {
            return Err(format!("en.ftl: missing key {key}"));
        }
        let catalogs = Self {
            english,
            portuguese,
        };
        catalogs.require_keys([WINDOW_TITLE])?;
        Ok(catalogs)
    }

    pub fn require_keys<'a>(&self, keys: impl IntoIterator<Item = &'a str>) -> Result<(), String> {
        for key in keys {
            if !self.english.contains_key(key) {
                return Err(format!("en.ftl: missing key {key}"));
            }
        }
        Ok(())
    }

    pub fn text(
        &self,
        language: Language,
        key: &str,
        arguments: &[(&str, &str)],
    ) -> Result<String, String> {
        let messages = match language {
            Language::English => &self.english,
            Language::BrazilianPortuguese => &self.portuguese,
        };
        let template = messages
            .get(key)
            .ok_or_else(|| format!("{}: missing key {key}", language.file()))?;
        let mut text = String::new();
        for part in template {
            match part {
                Part::Text(literal) => text.push_str(literal),
                Part::Argument(name) => {
                    let (_, value) = arguments
                        .iter()
                        .find(|(argument, _)| argument == name)
                        .ok_or_else(|| format!("{}: key {key} needs ${name}", language.file()))?;
                    text.push_str(value);
                }
            }
        }
        Ok(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_text_key_exists_in_every_language() {
        let catalogs = Catalogs::parse(
            include_str!("../../../../assets/text/en.ftl"),
            include_str!("../../../../assets/text/pt-BR.ftl"),
        )
        .unwrap();
        let tables = rol_data::Tables::parse(
            rol_data::TableBytes {
                player: include_bytes!("../../../../assets/tables/player.ron"),
                monsters: include_bytes!("../../../../assets/tables/monsters.ron"),
                spawns: include_bytes!("../../../../assets/tables/spawns.ron"),
                drops: include_bytes!("../../../../assets/tables/drops.ron"),
                skills: include_bytes!("../../../../assets/tables/skills.ron"),
                items: include_bytes!("../../../../assets/tables/items.ron"),
                progression: include_bytes!("../../../../assets/tables/progression.ron"),
                passives: include_bytes!("../../../../assets/tables/passives.ron"),
                supplies: include_bytes!("../../../../assets/tables/supplies.ron"),
            },
            rol_sim::TICK,
        )
        .unwrap();
        let keys = tables.monsters().iter().map(|kind| kind.name.as_str());
        catalogs.require_keys(keys).unwrap();
        catalogs
            .require_keys(
                tables
                    .progression()
                    .classes
                    .iter()
                    .map(|class| class.name.as_str()),
            )
            .unwrap();
        catalogs
            .require_keys(["loot-coins", "hud-health", "hud-respawning", "hud-coins"])
            .unwrap();
        catalogs
            .require_keys(tables.skills().iter().map(|skill| skill.name.as_str()))
            .unwrap();
        for language in [Language::English, Language::BrazilianPortuguese] {
            crate::ui::SkillBook::read(&tables, &catalogs, language).unwrap();
            crate::ui::SkillLabels::read(&catalogs, language).unwrap();
        }
        catalogs
            .require_keys(
                tables
                    .items()
                    .iter()
                    .map(|item| item.name.as_str())
                    .chain(tables.supplies().iter().map(|item| item.name.as_str())),
            )
            .unwrap();
        assert_eq!(
            catalogs.text(
                Language::BrazilianPortuguese,
                "monster-aggressive-name",
                &[]
            ),
            Ok("Monstro agressivo".to_owned())
        );
    }

    #[test]
    fn a_missing_key_or_argument_mismatch_names_the_language() {
        let english = "window-title = rol-v2\ngreeting = Hello, { $name }";
        let err = Catalogs::parse(english, "window-title = rol-v2")
            .err()
            .unwrap();
        assert_eq!(err, "pt-BR.ftl: missing key greeting");
        let portuguese = "window-title = rol-v2\ngreeting = Oi, { $player }";
        let err = Catalogs::parse(english, portuguese).err().unwrap();
        assert!(err.contains("pt-BR.ftl: key greeting has different arguments"));
    }

    #[test]
    fn messages_substitute_simple_fluent_arguments() {
        let english = "window-title = rol-v2\ngreeting = Hello, { $name }";
        let portuguese = "window-title = rol-v2\ngreeting = Oi, { $name }";
        let catalogs = Catalogs::parse(english, portuguese).unwrap();
        assert_eq!(
            catalogs.text(
                Language::BrazilianPortuguese,
                "greeting",
                &[("name", "Kai")]
            ),
            Ok("Oi, Kai".to_owned())
        );
        assert!(catalogs.text(Language::English, "greeting", &[]).is_err());
    }

    #[test]
    fn invalid_messages_name_the_file_and_line() {
        assert_eq!(
            parse(Language::English, "# comment\ngreeting = Hello, { name }").unwrap_err(),
            "en.ftl:2: expected a Fluent variable such as { $name }"
        );
        assert_eq!(
            parse(Language::English, "name = One\nname = Two").unwrap_err(),
            "en.ftl:2: duplicate key name"
        );
    }
}
