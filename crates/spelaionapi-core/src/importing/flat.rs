//! A variable that has others inside, as one for each: `a.b`.

use serde_json::Value;

use super::{Variable, Variables};
use crate::postman::{LARGEST, NotPostman, text_of};

/// The variables of an environment or of a folder.
pub(crate) struct Flat {
    pub variables: Variables,
    /// What is between a name and those inside it.
    between: char,
    /// How a name is written when it is one of those.
    part: fn(&str) -> String,
    /// Whether what has others inside is a variable too: all of it, as a JSON.
    keeps_whole: bool,
    /// How much they have, all together: each name has those that it is in.
    letters: u64,
}

impl Flat {
    pub fn new(between: char, part: fn(&str) -> String, keeps_whole: bool) -> Self {
        Self {
            variables: Variables::default(),
            between,
            part,
            keeps_whole,
            letters: 0,
        }
    }

    fn count(&mut self, letters: usize) -> Result<(), NotPostman> {
        self.letters += letters as u64;
        if self.letters > LARGEST {
            return Err(NotPostman::TooLarge);
        }
        Ok(())
    }

    /// `name` is a secret, with all that is inside of it, wherever it is said.
    pub fn keep_secret(&mut self, name: String) -> Result<(), NotPostman> {
        self.count(name.len())?;
        self.variables.secrets.insert(name);
        Ok(())
    }

    pub fn add(&mut self, name: String, value: String) -> Result<(), NotPostman> {
        self.add_with(name, value, Vec::new())
    }

    fn add_with(
        &mut self,
        name: String,
        value: String,
        inside: Vec<String>,
    ) -> Result<(), NotPostman> {
        self.count(name.len() + value.len())?;
        self.variables.all.push(Variable {
            name,
            value,
            inside,
        });
        Ok(())
    }

    /// Adds `name`, and each one that it has inside.
    pub fn flatten(&mut self, name: String, says: &Value) -> Result<(), NotPostman> {
        let between = self.between;
        let parts: Vec<(String, &Value)> = match says {
            Value::Object(own) => {
                let parts = own.iter();
                let part = self.part;
                parts
                    .map(|(inside, value)| (format!("{name}{between}{}", part(inside)), value))
                    .collect()
            }
            Value::Array(own) => {
                let parts = own.iter().enumerate();
                parts
                    .map(|(n, value)| (format!("{name}{between}{n}"), value))
                    .collect()
            }
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {
                return self.add(name, text_of(says));
            }
        };
        self.count(parts.iter().map(|(name, _)| name.len()).sum())?;
        if self.keeps_whole {
            let inside = parts.iter().map(|(name, _)| name.clone()).collect();
            self.add_with(name, says.to_string(), inside)?;
        }
        for (name, value) in parts {
            self.flatten(name, value)?;
        }
        Ok(())
    }
}
