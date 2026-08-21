use crate::{ActionId, ContextExpr, ContextStore};
use serde::{Deserialize, Serialize};
use std::{fmt, str::FromStr};
use thiserror::Error;

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
// Keyboard modifiers are independent domain flags; a bitset would obscure the
// serialized API without reducing the logical state represented here.
#[allow(clippy::struct_excessive_bools)]
pub struct KeyModifiers {
    pub primary: bool,
    pub control: bool,
    pub alt: bool,
    pub shift: bool,
    pub command: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct KeyStroke {
    pub key: String,
    pub modifiers: KeyModifiers,
}

impl KeyStroke {
    #[must_use]
    pub fn new(key: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            modifiers: KeyModifiers::default(),
        }
    }

    #[must_use]
    pub fn primary(mut self) -> Self {
        self.modifiers.primary = true;
        self
    }

    #[must_use]
    pub fn ctrl(mut self) -> Self {
        self.modifiers.control = true;
        self
    }

    #[must_use]
    pub fn alt(mut self) -> Self {
        self.modifiers.alt = true;
        self
    }

    #[must_use]
    pub fn shift(mut self) -> Self {
        self.modifiers.shift = true;
        self
    }

    #[must_use]
    pub fn command(mut self) -> Self {
        self.modifiers.command = true;
        self
    }
    /// Match a normalized binding stroke against an input stroke. `Primary` is
    /// a logical alias for Ctrl on Windows/Linux and Cmd on macOS; explicit
    /// Ctrl/Cmd bindings may still target the physical modifier.
    #[must_use]
    pub fn matches_input(&self, input: &Self) -> bool {
        if self.key != input.key
            || self.modifiers.alt != input.modifiers.alt
            || self.modifiers.shift != input.modifiers.shift
        {
            return false;
        }

        let explicit_raw = self.modifiers.control || self.modifiers.command;
        if self.modifiers.primary {
            if !input.modifiers.primary {
                return false;
            }
        } else if !explicit_raw && input.modifiers.primary {
            return false;
        }

        if self.modifiers.control {
            if !input.modifiers.control {
                return false;
            }
        } else if !self.modifiers.primary && input.modifiers.control {
            return false;
        }

        if self.modifiers.command {
            if !input.modifiers.command {
                return false;
            }
        } else if !self.modifiers.primary && input.modifiers.command {
            return false;
        }

        true
    }

    fn overlaps_on_platform(&self, other: &Self, primary_is_command: bool) -> bool {
        if self.key != other.key
            || self.modifiers.alt != other.modifiers.alt
            || self.modifiers.shift != other.modifiers.shift
        {
            return false;
        }

        [false, true].into_iter().any(|control| {
            [false, true].into_iter().any(|command| {
                let input = KeyStroke {
                    key: self.key.clone(),
                    modifiers: KeyModifiers {
                        primary: if primary_is_command { command } else { control },
                        control,
                        alt: self.modifiers.alt,
                        shift: self.modifiers.shift,
                        command,
                    },
                };
                self.matches_input(&input) && other.matches_input(&input)
            })
        })
    }
}

impl fmt::Display for KeyStroke {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.modifiers.primary {
            f.write_str("Primary+")?;
        }
        if self.modifiers.control {
            f.write_str("Ctrl+")?;
        }
        if self.modifiers.alt {
            f.write_str("Alt+")?;
        }
        if self.modifiers.shift {
            f.write_str("Shift+")?;
        }
        if self.modifiers.command {
            f.write_str("Cmd+")?;
        }
        f.write_str(&self.key)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct KeySequence(pub Vec<KeyStroke>);

impl KeySequence {
    #[must_use]
    pub fn single(stroke: KeyStroke) -> Self {
        Self(vec![stroke])
    }

    #[must_use]
    pub fn chord(first: KeyStroke, second: KeyStroke) -> Self {
        Self(vec![first, second])
    }

    #[must_use]
    pub fn then(mut self, stroke: KeyStroke) -> Self {
        self.0.push(stroke);
        self
    }

    #[must_use]
    pub fn matches_input(&self, input: &Self) -> bool {
        self.0.len() == input.0.len()
            && self
                .0
                .iter()
                .zip(&input.0)
                .all(|(binding, event)| binding.matches_input(event))
    }

    #[must_use]
    pub fn starts_with_input(&self, input: &[KeyStroke]) -> bool {
        self.0.len() >= input.len()
            && self
                .0
                .iter()
                .zip(input)
                .all(|(binding, event)| binding.matches_input(event))
    }

    /// True when both sequences can match the same physical input on at least
    /// one supported primary-modifier convention (Ctrl-primary or Cmd-primary).
    #[must_use]
    pub fn potentially_overlaps(&self, other: &Self) -> bool {
        if self.0.len() != other.0.len() {
            return false;
        }
        [false, true].into_iter().any(|primary_is_command| {
            self.0
                .iter()
                .zip(&other.0)
                .all(|(left, right)| left.overlaps_on_platform(right, primary_is_command))
        })
    }
}

impl fmt::Display for KeySequence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, stroke) in self.0.iter().enumerate() {
            if index > 0 {
                f.write_str(" ")?;
            }
            write!(f, "{stroke}")?;
        }
        Ok(())
    }
}

#[derive(Debug, Error)]
#[error("invalid key sequence: {0}")]
pub struct KeyParseError(String);

impl FromStr for KeySequence {
    type Err = KeyParseError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let mut result = Vec::new();
        for chord in value.split_whitespace() {
            let mut stroke = KeyStroke::new("");
            let parts: Vec<_> = chord.split('+').collect();
            if parts.is_empty() {
                return Err(KeyParseError(value.to_owned()));
            }
            for part in &parts[..parts.len().saturating_sub(1)] {
                match part.to_ascii_lowercase().as_str() {
                    "primary" | "mod" => stroke.modifiers.primary = true,
                    "ctrl" | "control" => stroke.modifiers.control = true,
                    "alt" | "option" => stroke.modifiers.alt = true,
                    "shift" => stroke.modifiers.shift = true,
                    "cmd" | "command" | "meta" => stroke.modifiers.command = true,
                    _ => return Err(KeyParseError(value.to_owned())),
                }
            }
            stroke.key = parts.last().unwrap_or(&"").to_string();
            if stroke.key.is_empty() {
                return Err(KeyParseError(value.to_owned()));
            }
            result.push(stroke);
        }
        if result.is_empty() {
            return Err(KeyParseError(value.to_owned()));
        }
        Ok(Self(result))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct KeyBinding {
    pub sequence: KeySequence,
    pub action: ActionId,
    pub when: ContextExpr,
    pub priority: i32,
}

impl KeyBinding {
    #[must_use]
    pub fn new(sequence: KeySequence, action: impl Into<ActionId>) -> Self {
        Self {
            sequence,
            action: action.into(),
            when: ContextExpr::Always,
            priority: 0,
        }
    }

    #[must_use]
    pub fn when(mut self, expr: ContextExpr) -> Self {
        self.when = expr;
        self
    }

    #[must_use]
    pub fn priority(mut self, value: i32) -> Self {
        self.priority = value;
        self
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Keymap {
    bindings: Vec<KeyBinding>,
}

impl Keymap {
    pub fn add(&mut self, binding: KeyBinding) {
        self.bindings.push(binding);
        self.bindings.sort_by_key(|b| std::cmp::Reverse(b.priority));
    }

    pub fn iter(&self) -> impl Iterator<Item = &KeyBinding> {
        self.bindings.iter()
    }

    pub fn remove_action(&mut self, action: &ActionId) {
        self.bindings.retain(|binding| &binding.action != action);
    }

    pub fn matching<'a, 'query>(
        &'a self,
        sequence: &'query KeySequence,
        contexts: &'query ContextStore,
    ) -> impl Iterator<Item = &'a KeyBinding> + 'query
    where
        'a: 'query,
    {
        self.bindings.iter().filter(move |binding| {
            binding.sequence.matches_input(sequence) && contexts.evaluate(&binding.when)
        })
    }

    #[must_use]
    pub fn conflicts(&self) -> Vec<(&KeyBinding, &KeyBinding)> {
        let mut out = Vec::new();
        for i in 0..self.bindings.len() {
            for j in (i + 1)..self.bindings.len() {
                if self.bindings[i]
                    .sequence
                    .potentially_overlaps(&self.bindings[j].sequence)
                {
                    out.push((&self.bindings[i], &self.bindings[j]));
                }
            }
        }
        out
    }
}

pub mod keys {
    use super::{KeySequence, KeyStroke};

    #[must_use]
    pub fn primary(key: impl Into<String>) -> KeySequence {
        KeySequence::single(KeyStroke::new(key).primary())
    }

    #[must_use]
    pub fn plain(key: impl Into<String>) -> KeySequence {
        KeySequence::single(KeyStroke::new(key))
    }
}
