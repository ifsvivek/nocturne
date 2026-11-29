//! Role-based access: permissions (stable string ids) make roles, roles make what a user may do (docs/dev/SERVER_PLAN.md section 10). Every route declares the permission it needs when it is registered ([`crate::module::ApiRouter`]); one middleware checks it.
use serde::{Deserialize, Serialize};

macro_rules! perms {
    ($($v:ident = $id:literal, $group:literal, $risky:literal, $desc:literal;)*) => {
        /// One permission. The string id is part of the API and of stored roles: never rename one.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        #[repr(u8)]
        pub enum Perm { $($v,)* }

        impl Perm {
            pub const ALL: &'static [Perm] = &[$(Perm::$v,)*];
            pub fn id(self) -> &'static str {
                match self { $(Perm::$v => $id,)* }
            }
            pub fn group(self) -> &'static str {
                match self { $(Perm::$v => $group,)* }
            }
            /// Powerful enough that the dashboard marks it.
            pub fn risky(self) -> bool {
                match self { $(Perm::$v => $risky,)* }
            }
            pub fn description(self) -> &'static str {
                match self { $(Perm::$v => $desc,)* }
            }
            pub fn parse(s: &str) -> Option<Perm> {
                match s { $($id => Some(Perm::$v),)* _ => None }
            }
        }
    };
}

perms! {
    ServerSettings = "server.settings", "Server", false, "Change server settings and switch modules on or off";
    ServerNetwork = "server.network", "Server", true, "Change how the server, the gateway and the tunnel are reached (addresses, ports, certificates)";
    ServerBackup = "server.backup", "Server", true, "Download a backup of the whole server and restore one";
    LogsView = "logs.view", "Server", false, "Read the server log";
    ActivityView = "activity.view", "Server", false, "See the activity log: sign-ins, playback, downloads, changes";
    TasksRun = "tasks.run", "Server", false, "See scheduled tasks and run them now";
    NotificationsManage = "notifications.manage", "Server", false, "Set up notification targets (webhook, ntfy, Discord)";
    UsersManage = "users.manage", "Users & access", false, "Create, edit, disable and delete users, and send invites";
    UsersManageAdmins = "users.manage_admins", "Users & access", true, "Manage users who can themselves manage users";
    RolesManage = "roles.manage", "Users & access", true, "Create, edit and delete roles";
    DevicesManageAll = "devices.manage_all", "Users & access", false, "See and sign out every user's devices and sessions";
    ApikeysOwn = "apikeys.own", "Users & access", false, "Create and revoke their own API keys";
    LibraryManage = "library.manage", "Library", false, "Manage the library manager: library folders, monitored titles, searches and grabs";
    LibraryScan = "library.scan", "Library", false, "Refresh titles and scan library folders";
    IndexersManage = "indexers.manage", "Library", false, "Add, change and test indexers";
    ProfilesManage = "profiles.manage", "Library", false, "Edit quality profiles";
    StorageManage = "storage.manage", "Library", false, "Manage storage roots, mounts and agents";
    SourcesManage = "sources.manage", "Library", false, "Add and sign in to other Jellyfin and NOCTURNE servers";
    DownloadsView = "downloads.view", "Downloads", false, "See the download queue, history and blocklist";
    DownloadsManage = "downloads.manage", "Downloads", false, "Pause, retry and remove downloads and change speed limits";
    RequestsCreate = "requests.create", "Requests", false, "Ask for titles and see their own requests";
    RequestsAutoApprove = "requests.auto_approve", "Requests", false, "Their requests are approved at once";
    RequestsApprove = "requests.approve", "Requests", false, "Approve other people's requests";
    RequestsManageAll = "requests.manage_all", "Requests", false, "See and cancel everyone's requests";
    GatewayManage = "gateway.manage", "Gateway & devices", false, "Manage the gateway: restart it, sign out devices, approve Quick Connect for anyone";
    GatewayRemoteControlAll = "gateway.remote_control_all", "Gateway & devices", false, "Remote-control other users' sessions and devices of other servers";
    MediaPlay = "media.play", "Media", false, "Sign in to Jellyfin apps and browse and play the libraries they may see";
    MediaDownload = "media.download", "Media", false, "Download files through the gateway";
    MediaHistory = "media.history", "Media", false, "Keep watched, resume and favourites";
    MediaSharedHistory = "media.shared_history", "Media", false, "Share watched, resume and favourites with the sources' own accounts and the local libraries (what the desktop app shows); without it a user's history is their own";
}

/// A set of permissions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Perms(u64);

impl Perms {
    pub const NONE: Perms = Perms(0);
    pub fn all() -> Self {
        Perm::ALL.iter().fold(Self::NONE, |s, p| s.with(*p))
    }
    pub fn of(list: &[Perm]) -> Self {
        list.iter().fold(Self::NONE, |s, p| s.with(*p))
    }
    /// Unknown ids are ignored (a role stored by a newer server).
    pub fn parse<S: AsRef<str>>(ids: &[S]) -> Self {
        Self::of(
            &ids.iter()
                .filter_map(|s| Perm::parse(s.as_ref()))
                .collect::<Vec<_>>(),
        )
    }
    pub fn with(self, p: Perm) -> Self {
        Self(self.0 | 1 << p as u8)
    }
    pub fn has(self, p: Perm) -> bool {
        self.0 & (1 << p as u8) != 0
    }
    pub fn union(self, o: Self) -> Self {
        Self(self.0 | o.0)
    }
    pub fn contains(self, o: Self) -> bool {
        self.0 & o.0 == o.0
    }
    pub fn list(self) -> Vec<Perm> {
        Perm::ALL.iter().copied().filter(|p| self.has(*p)).collect()
    }
    pub fn ids(self) -> Vec<String> {
        self.list().iter().map(|p| p.id().to_string()).collect()
    }
}

/// What a route needs. Every route has one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Need {
    /// No credential (health, setup, sign-in, invites).
    Public,
    /// Any signed-in user; the handler scopes to their own data.
    SignedIn,
    Perm(Perm),
}

impl Need {
    pub fn label(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::SignedIn => "signed_in",
            Self::Perm(p) => p.id(),
        }
    }
}

impl From<Perm> for Need {
    fn from(p: Perm) -> Self {
        Self::Perm(p)
    }
}

pub const OWNER: &str = "owner";
pub const ADMIN: &str = "admin";
pub const MEMBER: &str = "member";
pub const RESTRICTED: &str = "restricted";

/// The built-in roles: key, name, summary, default permissions. Owner always has every permission and is the only role that manages owners.
pub fn builtin() -> Vec<(&'static str, &'static str, &'static str, Perms)> {
    use Perm::*;
    let play = [MediaPlay, MediaHistory];
    vec![
        (
            OWNER,
            "Owner",
            "Everything, including managing administrators, server settings and backups. There is always at least one owner.",
            Perms::all(),
        ),
        (
            ADMIN,
            "Administrator",
            "Everything except managing owners.",
            Perms::all(),
        ),
        (
            "library_manager",
            "Library manager",
            "Runs the library: library manager, downloads, indexers, profiles, storage, scans and request approval. No users, no server or network settings.",
            Perms::of(&[
                LibraryManage,
                LibraryScan,
                IndexersManage,
                ProfilesManage,
                StorageManage,
                DownloadsView,
                DownloadsManage,
                RequestsCreate,
                RequestsAutoApprove,
                RequestsApprove,
                RequestsManageAll,
                TasksRun,
                ApikeysOwn,
                MediaPlay,
                MediaHistory,
                MediaDownload,
            ]),
        ),
        (
            MEMBER,
            "Member",
            "Browses and plays their libraries, asks for titles, manages their own profile, API keys and devices.",
            Perms::of(&[RequestsCreate, ApikeysOwn, MediaPlay, MediaHistory]),
        ),
        (
            "restricted",
            "Restricted / Kids",
            "Browses and plays only, within their parental limit. No requests.",
            Perms::of(&play),
        ),
        (
            "guest",
            "Guest",
            "Browses and plays a chosen set of libraries. Nothing they watch is remembered.",
            Perms::of(&[MediaPlay]),
        ),
    ]
}

/// The role every user created before roles existed gets: an admin became Owner, anyone else Member.
pub fn legacy_role(admin: bool) -> &'static str {
    if admin { OWNER } else { MEMBER }
}

/// Group names in display order.
pub const GROUPS: [&str; 7] = [
    "Server",
    "Users & access",
    "Library",
    "Downloads",
    "Requests",
    "Gateway & devices",
    "Media",
];

#[derive(Serialize, Deserialize)]
pub struct PermInfo {
    pub id: String,
    pub group: String,
    pub description: String,
    pub risky: bool,
}

pub fn catalogue() -> Vec<PermInfo> {
    Perm::ALL
        .iter()
        .map(|p| PermInfo {
            id: p.id().into(),
            group: p.group().into(),
            description: p.description().into(),
            risky: p.risky(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_round_trip_and_fit_the_mask() {
        assert!(Perm::ALL.len() <= 64);
        for p in Perm::ALL {
            assert_eq!(Perm::parse(p.id()), Some(*p));
            assert!(GROUPS.contains(&p.group()), "{p:?}");
        }
        let s = Perms::parse(&["media.play", "nope", "users.manage"]);
        assert_eq!(s.list(), vec![Perm::UsersManage, Perm::MediaPlay]);
        assert!(Perms::all().contains(s) && !s.contains(Perms::all()));
    }

    #[test]
    fn built_in_roles_say_what_the_plan_says() {
        let r = |k: &str| builtin().into_iter().find(|b| b.0 == k).unwrap().3;
        assert_eq!(r(OWNER), Perms::all());
        let lm = r("library_manager");
        assert!(lm.has(Perm::LibraryManage) && lm.has(Perm::RequestsApprove));
        assert!(
            !lm.has(Perm::UsersManage)
                && !lm.has(Perm::ServerSettings)
                && !lm.has(Perm::ServerNetwork)
        );
        let m = r(MEMBER);
        assert!(
            m.has(Perm::RequestsCreate) && m.has(Perm::MediaPlay) && !m.has(Perm::DownloadsView)
        );
        let k = r("restricted");
        assert!(k.has(Perm::MediaPlay) && !k.has(Perm::RequestsCreate));
        let g = r("guest");
        assert!(g.has(Perm::MediaPlay) && !g.has(Perm::MediaHistory));
    }
}
