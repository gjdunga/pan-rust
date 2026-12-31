//! Port of `pan/data/xref.{h,cc}`.
//!
//! An `Xref` holds one target per `(server, group)`. It parses `Xref` header
//! values, such as `news.example.org comp.lang.rust:1234 alt.test:42`.

use std::cmp::Ordering;
use std::collections::BTreeSet;

use crate::article_number::ArticleNumber;
use crate::newsgroup::NewsgroupName;

/// A `(server, group, number)` location of an article.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub server: String,
    pub group: NewsgroupName,
    pub number: u64,
}

impl Target {
    pub fn new(server: impl Into<String>, group: NewsgroupName, number: u64) -> Self {
        Target {
            server: server.into(),
            group,
            number,
        }
    }
}

/// A set of article locations across servers and groups.
#[derive(Clone, Debug, Default)]
pub struct Xref {
    targets: Vec<Target>,
}

impl Xref {
    pub fn new() -> Self {
        Xref::default()
    }

    pub fn size(&self) -> usize {
        self.targets.len()
    }

    pub fn empty(&self) -> bool {
        self.targets.is_empty()
    }

    pub fn clear(&mut self) {
        self.targets.clear();
    }

    /// The targets, sorted by server then group.
    pub fn targets(&self) -> &[Target] {
        &self.targets
    }

    /// Iterate over the targets, sorted by server then group.
    pub fn iter(&self) -> impl Iterator<Item = &Target> {
        self.targets.iter()
    }

    /// Insert one target. Fails (returns false) when `server + group` already
    /// exists.
    pub fn insert(&mut self, server: &str, group: &NewsgroupName, number: u64) -> bool {
        if self
            .targets
            .iter()
            .any(|t| t.server == server && t.group == *group)
        {
            return false;
        }
        let index = self
            .targets
            .partition_point(|t| match t.server.as_str().cmp(server) {
                Ordering::Less => true,
                Ordering::Greater => false,
                Ordering::Equal => t.group.as_str() < group.as_str(),
            });
        self.targets
            .insert(index, Target::new(server, group.clone(), number));
        true
    }

    /// Insert all targets from another `Xref`. Existing `(server, group)`
    /// entries are kept.
    pub fn insert_xref(&mut self, other: &Xref) {
        for target in &other.targets {
            self.insert(&target.server, &target.group, target.number);
        }
    }

    /// Parse an `Xref` header value for `server` and insert its targets.
    /// Malformed tokens are skipped.
    pub fn insert_header_value(&mut self, server: &str, value: &str) {
        if server.is_empty() {
            return;
        }
        for token in value.split_whitespace() {
            let Some((group_text, number_text)) = token.split_once(':') else {
                continue;
            };
            let Ok(group) = NewsgroupName::new(group_text) else {
                continue;
            };
            let Ok(number) = number_text.parse::<ArticleNumber>() else {
                continue;
            };
            self.insert(server, &group, number.get());
        }
    }

    /// Remove all targets for `server`.
    pub fn remove_server(&mut self, server: &str) {
        self.targets.retain(|t| t.server != server);
    }

    /// Remove targets for `(server, group)` with a number less than
    /// `less_than`.
    pub fn remove_targets_less_than(
        &mut self,
        server: &str,
        group: &NewsgroupName,
        less_than: u64,
    ) {
        self.targets
            .retain(|t| t.server != server || t.group != *group || t.number >= less_than);
    }

    /// True when any target belongs to `server`.
    pub fn has_server(&self, server: &str) -> bool {
        self.targets.iter().any(|t| t.server == server)
    }

    /// The first target for `server`: lowest group name.
    pub fn find(&self, server: &str) -> Option<(&NewsgroupName, u64)> {
        self.targets
            .iter()
            .find(|t| t.server == server)
            .map(|t| (&t.group, t.number))
    }

    /// The article number for `(server, group)`, or 0 when absent.
    pub fn find_number(&self, server: &str, group: &NewsgroupName) -> u64 {
        self.targets
            .iter()
            .find(|t| t.server == server && t.group == *group)
            .map(|t| t.number)
            .unwrap_or(0)
    }

    /// All servers that have at least one target.
    pub fn get_servers(&self) -> BTreeSet<String> {
        self.targets.iter().map(|t| t.server.clone()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn g(name: &str) -> NewsgroupName {
        name.parse().unwrap()
    }

    #[test]
    fn insert_and_find_number() {
        let mut s = Xref::new();
        assert!(s.insert("server1", &g("group1"), 100));
        assert_eq!(s.size(), 1);
        assert!(s.insert("server2", &g("group1"), 200));
        assert_eq!(s.size(), 2);
        assert!(s.insert("server3", &g("group1"), 300));
        assert_eq!(s.size(), 3);
        // Already have server1 + group1: this insert fails.
        assert!(!s.insert("server1", &g("group1"), 300));
        assert_eq!(s.size(), 3);
        assert!(s.insert("server1", &g("group2"), 300));
        assert_eq!(s.size(), 4);

        assert_eq!(s.find_number("server1", &g("group1")), 100);
        assert_eq!(s.find_number("server2", &g("group1")), 200);
        assert_eq!(s.find_number("server3", &g("group1")), 300);
        assert_eq!(s.find_number("server1", &g("group2")), 300);
        assert_eq!(s.find_number("server1", &g("group3")), 0);
        assert_eq!(s.find_number("server4", &g("group1")), 0);
    }

    #[test]
    fn remove_server_and_clear() {
        let mut s = Xref::new();
        s.insert("server1", &g("group1"), 100);
        s.insert("server2", &g("group1"), 200);
        s.insert("server3", &g("group1"), 300);
        s.insert("server1", &g("group2"), 300);

        s.remove_server("server1");
        assert_eq!(s.size(), 2);
        for target in s.iter() {
            assert_ne!(target.server, "server1");
        }
        s.clear();
        assert!(s.empty());
    }

    #[test]
    fn xref_header_values() {
        let mut s = Xref::new();
        s.insert_header_value(
            "netfront",
            "news.netfront.net alt.zen:175094 alt.religion.buddhism:10033 talk.religion.buddhism:170169",
        );
        assert_eq!(s.size(), 3);
        s.insert_header_value(
            "froody",
            "news.froody.org alt.zen:666 alt.religion.buddhism:999 talk.religion.buddhism:333",
        );
        assert_eq!(s.size(), 6);

        let servers = s.get_servers();
        assert_eq!(servers.len(), 2);
        assert!(servers.contains("froody"));
        assert!(servers.contains("netfront"));

        assert!(s.has_server("froody"));
        assert!(s.has_server("netfront"));
        assert!(!s.has_server("foo"));

        s.remove_server("froody");
        assert_eq!(s.size(), 3);
        assert!(!s.has_server("froody"));
        assert!(s.has_server("netfront"));

        s.remove_targets_less_than("netfront", &g("alt.zen"), 100000);
        assert_eq!(s.size(), 3);
        s.remove_targets_less_than("netfront", &g("alt.zen"), 200000);
        assert_eq!(s.size(), 2);

        let (group, number) = s.find("netfront").unwrap();
        assert_ne!(number, 175094);
        assert!(number == 10033 || number == 170169);
        if number == 10033 {
            assert_eq!(group.as_str(), "alt.religion.buddhism");
        } else {
            assert_eq!(group.as_str(), "talk.religion.buddhism");
        }

        let mut x = Xref::new();
        x.insert_xref(&s);
        x.insert_xref(&s);
        assert_eq!(x.size(), 2);
    }

    #[test]
    fn malformed_tokens_are_skipped() {
        let mut s = Xref::new();
        let headers = crate::headers::Headers::parse(
            "Xref: news.example.org comp.lang.rust:1234 bogus alt.test:42 bad..group:9 alt.bad:12x alt.zero:0\n",
        )
        .unwrap();
        s.insert_header_value("srv", headers.get("Xref").unwrap());
        assert_eq!(s.size(), 3);
        assert_eq!(s.find_number("srv", &g("comp.lang.rust")), 1234);
        assert_eq!(s.find_number("srv", &g("alt.test")), 42);
        assert_eq!(s.find_number("srv", &g("alt.zero")), 0);
        assert_eq!(s.targets()[0].group.as_str(), "alt.test");
        assert_eq!(s.targets()[1].group.as_str(), "alt.zero");
        assert_eq!(s.targets()[2].group.as_str(), "comp.lang.rust");
    }

    #[test]
    fn empty_server_is_ignored() {
        let mut s = Xref::new();
        s.insert_header_value("", "news.example.org alt.test:42");
        assert!(s.empty());
    }
}
