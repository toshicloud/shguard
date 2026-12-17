use super::reads::basename;

/// The domain of a high-risk core program.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CommandDomain {
    /// It creates, changes or removes files: `rm`, `cp`, `tee`, and `uniq`, which writes its second operand.
    FilesystemMutation,
    /// Version control: `git`, `jj`.
    Vcs,
    /// It reaches the network.
    Network,
    /// It runs the command it is given, as another user or under other limits, or is a shell.
    PrivilegeAndRunners,
    /// It runs a script or expression over its input, and may write or run commands from it: `find`, `awk`,
    /// `sed`, `sort`.
    ScriptedSearchAndTransform,
    /// A package manager or build driver, which runs the project's scripts.
    PackageAndBuild,
}

/// Each high-risk core program and its domain.
pub const HIGH_RISK_CORE_BINARIES: &[(&str, CommandDomain)] = &[
    ("rm", CommandDomain::FilesystemMutation),
    ("mv", CommandDomain::FilesystemMutation),
    ("cp", CommandDomain::FilesystemMutation),
    ("chmod", CommandDomain::FilesystemMutation),
    ("chown", CommandDomain::FilesystemMutation),
    ("ln", CommandDomain::FilesystemMutation),
    ("dd", CommandDomain::FilesystemMutation),
    ("tee", CommandDomain::FilesystemMutation),
    ("touch", CommandDomain::FilesystemMutation),
    ("mkdir", CommandDomain::FilesystemMutation),
    ("rmdir", CommandDomain::FilesystemMutation),
    ("truncate", CommandDomain::FilesystemMutation),
    ("shred", CommandDomain::FilesystemMutation),
    ("uniq", CommandDomain::FilesystemMutation),
    ("git", CommandDomain::Vcs),
    ("jj", CommandDomain::Vcs),
    ("curl", CommandDomain::Network),
    ("wget", CommandDomain::Network),
    ("ssh", CommandDomain::Network),
    ("scp", CommandDomain::Network),
    ("rsync", CommandDomain::Network),
    ("nc", CommandDomain::Network),
    ("netcat", CommandDomain::Network),
    ("socat", CommandDomain::Network),
    ("ping", CommandDomain::Network),
    ("dig", CommandDomain::Network),
    ("nslookup", CommandDomain::Network),
    ("host", CommandDomain::Network),
    ("env", CommandDomain::PrivilegeAndRunners),
    ("sudo", CommandDomain::PrivilegeAndRunners),
    ("doas", CommandDomain::PrivilegeAndRunners),
    ("su", CommandDomain::PrivilegeAndRunners),
    ("xargs", CommandDomain::PrivilegeAndRunners),
    ("timeout", CommandDomain::PrivilegeAndRunners),
    ("nice", CommandDomain::PrivilegeAndRunners),
    ("nohup", CommandDomain::PrivilegeAndRunners),
    ("chroot", CommandDomain::PrivilegeAndRunners),
    ("sh", CommandDomain::PrivilegeAndRunners),
    ("bash", CommandDomain::PrivilegeAndRunners),
    ("zsh", CommandDomain::PrivilegeAndRunners),
    ("dash", CommandDomain::PrivilegeAndRunners),
    ("fish", CommandDomain::PrivilegeAndRunners),
    ("find", CommandDomain::ScriptedSearchAndTransform),
    ("awk", CommandDomain::ScriptedSearchAndTransform),
    ("gawk", CommandDomain::ScriptedSearchAndTransform),
    ("mawk", CommandDomain::ScriptedSearchAndTransform),
    ("nawk", CommandDomain::ScriptedSearchAndTransform),
    ("sed", CommandDomain::ScriptedSearchAndTransform),
    ("sort", CommandDomain::ScriptedSearchAndTransform),
    ("npm", CommandDomain::PackageAndBuild),
    ("npx", CommandDomain::PackageAndBuild),
    ("pnpm", CommandDomain::PackageAndBuild),
    ("yarn", CommandDomain::PackageAndBuild),
    ("bun", CommandDomain::PackageAndBuild),
    ("pip", CommandDomain::PackageAndBuild),
    ("pip3", CommandDomain::PackageAndBuild),
    ("uv", CommandDomain::PackageAndBuild),
    ("cargo", CommandDomain::PackageAndBuild),
    ("go", CommandDomain::PackageAndBuild),
    ("brew", CommandDomain::PackageAndBuild),
    ("apt", CommandDomain::PackageAndBuild),
    ("apt-get", CommandDomain::PackageAndBuild),
    ("make", CommandDomain::PackageAndBuild),
    ("just", CommandDomain::PackageAndBuild),
];

/// The domain of `program`, matched by its last path component, when it is a high-risk core program.
pub fn command_domain(program: &str) -> Option<CommandDomain> {
    let name = basename(program);
    HIGH_RISK_CORE_BINARIES
        .iter()
        .find(|(binary, _)| *binary == name)
        .map(|(_, domain)| *domain)
}

/// Whether `program`, matched by its last path component, is a high-risk core program.
pub fn is_high_risk_core_binary(program: &str) -> bool {
    command_domain(program).is_some()
}
