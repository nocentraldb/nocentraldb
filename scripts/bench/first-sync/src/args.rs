//! `--name value` arguments.

use std::collections::BTreeMap;

pub struct Args(BTreeMap<String, String>);

impl Args {
    pub fn parse(given: impl Iterator<Item = String>) -> Args {
        let given: Vec<String> = given.collect();
        let mut map = BTreeMap::new();
        for pair in given.chunks(2) {
            match pair {
                [name, value] if name.starts_with("--") => {
                    map.insert(name[2..].to_owned(), value.clone());
                }
                _ => panic!("arguments come as --name value: {pair:?}"),
            }
        }
        Args(map)
    }

    pub fn get(&self, name: &str) -> &str {
        self.0
            .get(name)
            .unwrap_or_else(|| panic!("--{name} is missing"))
    }

    pub fn number(&self, name: &str) -> u64 {
        self.get(name)
            .parse()
            .unwrap_or_else(|_| panic!("--{name} takes a number"))
    }

    pub fn number_or(&self, name: &str, default: u64) -> u64 {
        self.0.get(name).map_or(default, |_| self.number(name))
    }
}
