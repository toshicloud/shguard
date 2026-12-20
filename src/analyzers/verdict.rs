//! What a command does as an analyzer builds it up: its effects and the scope they touch, or the
//! reason it refuses. [`Analysis::verdict`] converts an [`Outcome`] into a [`CommandVerdict`].

use std::fmt;

/// A side-effect class that a command may perform.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Effect {
    /// Reads files or repository state.
    Read,
    /// Writes or creates files or repository state.
    Write,
    /// Reaches remote hosts or DNS resolvers.
    Network,
    /// Runs another program, hook, filter, or shell command line.
    Exec,
}

/// The resources a command touches when its scope can be named from `argv` alone.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Scope {
    /// Paths read by the command.
    pub read_paths: Vec<String>,
    /// Paths written by the command.
    pub write_paths: Vec<String>,
    /// Hosts reached by the command.
    pub hosts: Vec<String>,
    /// Other resources, each formatted `<kind>.<op>:<key>`.
    pub resources: Vec<String>,
}

/// The final verdict for a command invocation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandVerdict {
    /// The command could not be analyzed safely; its scope is unknown.
    Refused(String),
    /// The command's effects were determined. `scope` is `None` when the effects are known but
    /// what they touch cannot be named from `argv` alone.
    Analyzed {
        /// Unique effects, in the order discovered.
        effects: Vec<Effect>,
        /// Concrete scope when known, or `None` when unknown.
        scope: Option<Scope>,
    },
}

/// Why an analyzer refuses a command. A refused command has an unknown scope, never a narrower one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal(pub String);

impl Refusal {
    /// Creates a refusal for `why`.
    pub fn new(why: impl Into<String>) -> Refusal {
        Refusal(why.into())
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// An analyzer's answer: what the command does, or why it cannot say.
pub type Outcome = Result<Analysis, Refusal>;

/// What a command does: its effects, the paths, hosts and resources they touch, and whether those
/// can be named at all.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Analysis {
    /// The effects, each once, in the order the analyzer met them.
    pub effects: Vec<Effect>,
    /// The paths it reads.
    pub read: Vec<String>,
    /// The paths it writes.
    pub write: Vec<String>,
    /// The hosts it reaches.
    pub hosts: Vec<String>,
    /// Its other resources, each `<kind>.<op>:<key>`.
    pub resources: Vec<String>,
    /// The effects are known but what they touch is not: the verdict carries no scope, which
    /// leaves it unknown.
    pub unknown_scope: bool,
}

impl Analysis {
    /// Nothing: a command that touches no file, host or resource.
    pub fn none() -> Analysis {
        Analysis::default()
    }

    /// Adds `effect`, once.
    pub fn effect(&mut self, effect: Effect) -> &mut Analysis {
        if !self.effects.contains(&effect) {
            self.effects.push(effect);
        }
        self
    }

    /// Adds a read of `path`.
    pub fn read(&mut self, path: String) -> &mut Analysis {
        self.effect(Effect::Read);
        push_once(&mut self.read, path);
        self
    }

    /// Adds a write of `path`.
    pub fn write(&mut self, path: String) -> &mut Analysis {
        self.effect(Effect::Write);
        push_once(&mut self.write, path);
        self
    }

    /// Adds a request to `host`.
    pub fn host(&mut self, host: String) -> &mut Analysis {
        self.effect(Effect::Network);
        push_once(&mut self.hosts, host);
        self
    }

    /// Marks what the effects touch as unknown.
    pub fn unknown(&mut self) -> &mut Analysis {
        self.unknown_scope = true;
        self
    }

    /// Adds everything `other` does: the effect sets compose, and one unknown scope makes the
    /// whole unknown.
    pub fn merge(&mut self, other: Analysis) -> &mut Analysis {
        for effect in other.effects {
            self.effect(effect);
        }
        for path in other.read {
            push_once(&mut self.read, path);
        }
        for path in other.write {
            push_once(&mut self.write, path);
        }
        for host in other.hosts {
            push_once(&mut self.hosts, host);
        }
        for resource in other.resources {
            push_once(&mut self.resources, resource);
        }
        self.unknown_scope |= other.unknown_scope;
        self
    }

    /// Converts this analysis into a [`CommandVerdict`].
    pub fn into_verdict(self) -> CommandVerdict {
        let scope = (!self.unknown_scope).then_some(Scope {
            read_paths: self.read,
            write_paths: self.write,
            hosts: self.hosts,
            resources: self.resources,
        });
        CommandVerdict::Analyzed {
            effects: self.effects,
            scope,
        }
    }

    /// The verdict for an outcome: the effects with their scope, the effects alone when the scope
    /// is unknown, or the refusal with neither.
    pub fn verdict(outcome: Outcome) -> CommandVerdict {
        match outcome {
            Err(Refusal(why)) => CommandVerdict::Refused(why),
            Ok(analysis) => analysis.into_verdict(),
        }
    }
}

impl From<Analysis> for CommandVerdict {
    fn from(analysis: Analysis) -> Self {
        analysis.into_verdict()
    }
}

impl From<Outcome> for CommandVerdict {
    fn from(outcome: Outcome) -> Self {
        Analysis::verdict(outcome)
    }
}

fn push_once(list: &mut Vec<String>, item: String) {
    if !list.contains(&item) {
        list.push(item);
    }
}
