//! Server administration in the window: moderation of people (poke, kick,
//! ban), channel management, a channel password prompt, and the window with
//! server groups, their permissions and the ban list.
//!
//! Every action is a bridge `admin` command; the server decides whether we may
//! do it, and its refusal is shown in plain Portuguese. This text lives here,
//! beside the screens it belongs to.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::{Duration, Instant};

use egui::{Align2, CornerRadius, FontId, Margin, RichText, Stroke};
use serde_json::{json, Value};

use super::home::dialog_window;
use super::peer::menu_item;
use super::App;
use crate::protocol::{ChannelInfo, Command};
use crate::strings::Strings;
use crate::theme::{self, icon, Tone};

pub(super) type Row = BTreeMap<String, String>;

/// Which kind of group a screen or request is about: both have the same
/// operations under different names.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    /// A server group.
    Server,
    /// A channel group.
    Channel,
    /// The permissions set on one channel itself.
    ChannelPerm,
    /// The permissions set on one person (by database id).
    ClientPerm,
}

impl Kind {
    /// Groups are listed by the server and can be created and deleted; a
    /// channel or a person is only picked from what the snapshot shows.
    fn is_group(self) -> bool {
        matches!(self, Kind::Server | Kind::Channel)
    }

    /// The column that holds a group's id in the server's list.
    fn id_key(self) -> &'static str {
        match self {
            Kind::Channel => "cgid",
            _ => "sgid",
        }
    }

    /// Group kinds only; the others are never listed by the server.
    fn list(self) -> &'static str {
        match self {
            Kind::Channel => "channel_groups",
            _ => "server_groups",
        }
    }

    /// The argument that names what the permissions belong to.
    fn subject_key(self) -> &'static str {
        match self {
            Kind::Server | Kind::Channel => "group",
            Kind::ChannelPerm => "channel",
            Kind::ClientPerm => "db_id",
        }
    }

    /// `{subject_key: id}`, the arguments that pick whose permissions.
    fn subject(self, id: u64) -> Value {
        let mut args = json!({});
        args[self.subject_key()] = id.into();
        args
    }

    fn permissions(self) -> &'static str {
        match self {
            Kind::Server => "server_group_permissions",
            Kind::Channel => "channel_group_permissions",
            Kind::ChannelPerm => "channel_permissions",
            Kind::ClientPerm => "client_permissions",
        }
    }

    fn set_permission(self) -> &'static str {
        match self {
            Kind::Server => "server_group_set_permission",
            Kind::Channel => "channel_group_set_permission",
            Kind::ChannelPerm => "channel_set_permission",
            Kind::ClientPerm => "client_set_permission",
        }
    }

    fn remove_permission(self) -> &'static str {
        match self {
            Kind::Server => "server_group_remove_permission",
            Kind::Channel => "channel_group_remove_permission",
            Kind::ChannelPerm => "channel_remove_permission",
            Kind::ClientPerm => "client_remove_permission",
        }
    }

    fn own_gate_permission(self) -> &'static str {
        match self {
            Kind::Server | Kind::Channel => "i_group_modify_power",
            Kind::ChannelPerm => "i_channel_permission_modify_power",
            Kind::ClientPerm => "i_client_permission_modify_power",
        }
    }

    fn target_needed_permission(self) -> &'static str {
        match self {
            Kind::Server | Kind::Channel => "i_group_needed_modify_power",
            Kind::ChannelPerm => "i_channel_needed_permission_modify_power",
            Kind::ClientPerm => "i_client_needed_permission_modify_power",
        }
    }

    fn create_permission(self) -> &'static str {
        match self {
            Kind::Channel => "b_virtualserver_channelgroup_create",
            _ => "b_virtualserver_servergroup_create",
        }
    }

    fn delete_permission(self) -> &'static str {
        match self {
            Kind::Channel => "b_virtualserver_channelgroup_delete",
            _ => "b_virtualserver_servergroup_delete",
        }
    }

    /// Group kinds only (the buttons are not shown for the others).
    fn create(self) -> &'static str {
        match self {
            Kind::Channel => "channel_group_create",
            _ => "server_group_create",
        }
    }

    fn rename(self) -> &'static str {
        match self {
            Kind::Channel => "channel_group_rename",
            _ => "server_group_rename",
        }
    }

    fn delete(self) -> &'static str {
        match self {
            Kind::Channel => "channel_group_delete",
            _ => "server_group_delete",
        }
    }
}

const TOAST_SECS: u64 = 6;
/// More than this many unanswered requests means the bridge is not answering.
const PENDING_MAX: usize = 64;

/// How long a ban lasts, in the order of the dialog's list.
const BAN_CHOICES: [(&str, u64); 4] = [
    ("1 hora", 3_600),
    ("1 dia", 86_400),
    ("1 semana", 604_800),
    ("Para sempre", 0),
];

/// Effective powers needed to decide which permission controls may be shown.
/// A missing or refused value is unknown and keeps the affected control
/// read-only; it is never treated as zero.
const BASE_PERMISSIONS: &[&str] = &[
    "i_permission_modify_power",
    "b_permission_modify_power_ignore",
    "i_group_modify_power",
    "i_channel_permission_modify_power",
    "i_client_permission_modify_power",
    "i_group_member_add_power",
    "i_group_member_remove_power",
    "b_client_ban_delete",
    "b_virtualserver_servergroup_create",
    "b_virtualserver_servergroup_delete",
    "b_virtualserver_channelgroup_create",
    "b_virtualserver_channelgroup_delete",
    "b_channel_create_child",
    "b_channel_create_permanent",
    "b_channel_modify_name",
    "b_channel_modify_topic",
    "b_channel_modify_password",
    "b_virtualserver_modify_name",
    "b_virtualserver_modify_welcomemessage",
    "b_virtualserver_modify_maxclients",
    "b_virtualserver_modify_password",
];

/// The grant permission associated with `permission` (see the TeamSpeak
/// permission model: `b_x` and `i_x` both use `i_needed_modify_power_x`).
fn grant_permission(permission: &str) -> Option<String> {
    let suffix = permission
        .strip_prefix("b_")
        .or_else(|| permission.strip_prefix("i_"))?;
    (!suffix.is_empty()).then(|| format!("i_needed_modify_power_{suffix}"))
}

fn permission_value(rows: &[Row], name: &str) -> Option<i32> {
    rows.iter()
        .find(|row| field(row, "permsid") == name)
        .and_then(|row| field(row, "permvalue").parse().ok())
}

fn target_needed_power(kind: Kind, rows: &[Row], loaded: bool) -> Option<i32> {
    loaded.then(|| permission_value(rows, kind.target_needed_permission()).unwrap_or(0))
}

/// A permission write waiting for the effective powers needed to authorize it.
pub(super) struct PermissionWrite {
    kind: Kind,
    group: u64,
    permission: String,
    value: i32,
    negated: bool,
    skip: bool,
    remove: bool,
    needed_power: i32,
    target_loaded: bool,
}

/// What to do with the answer to a request.
pub(super) enum Purpose {
    /// Say this when it worked.
    Done(&'static str),
    /// Say this, then read the group's permissions again.
    Edited(Kind, u64, &'static str),
    /// Say this, then read the list of groups again.
    GroupsChanged(Kind, &'static str),
    Groups(Kind),
    Catalog,
    OwnPermissions {
        names: Vec<String>,
        then: Option<Box<PermissionWrite>>,
    },
    MyPermissions(u64),
    GroupPermissions(Kind, u64),
    Bans,
    /// The server's regular groups, for a person's group dialog.
    DialogGroups,
    /// The groups this person (by database id) belongs to.
    PersonGroups(u64),
    /// Say this, then read the person's groups again.
    MemberChanged(u64, &'static str),
    /// The server's settings were saved: the form follows the server again.
    ServerSaved,
    /// A privilege key was redeemed: what we may do has changed.
    KeyUsed,
    /// The channel groups, for a person's channel group dialog.
    ChannelGroupList,
}

pub(super) enum AdminDialog {
    /// The channel group one person has in the channel they are in: one is
    /// chosen at a time.
    ChannelGroup {
        db_id: u64,
        name: String,
        channel: u64,
        groups: Vec<Row>,
    },
    /// The server groups one person belongs to, each with a check box.
    Memberships {
        db_id: u64,
        name: String,
        groups: Vec<Row>,
        /// `None` until the server has answered.
        member: Option<HashSet<u64>>,
    },
    Poke {
        client: u16,
        name: String,
        text: String,
    },
    Kick {
        client: u16,
        name: String,
        from_server: bool,
        reason: String,
    },
    Ban {
        client: u16,
        name: String,
        choice: usize,
        reason: String,
    },
    ChannelCreate {
        parent: Option<u64>,
        parent_name: Option<String>,
        name: String,
        password: String,
    },
    ChannelEdit {
        id: u64,
        name: String,
        topic: String,
        password: String,
        /// What the channel had when the dialog opened.
        original_name: String,
        original_topic: String,
        can_name: bool,
        can_topic: bool,
        can_password: bool,
    },
    ChannelDelete {
        id: u64,
        name: String,
    },
    JoinPassword {
        channel: u64,
        name: String,
        password: String,
    },
    /// A new group (`id` None) or a new name for one.
    GroupName {
        kind: Kind,
        id: Option<u64>,
        name: String,
    },
    GroupDelete {
        kind: Kind,
        id: u64,
        name: String,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Overview,
    Groups,
    ChannelGroups,
    ChannelPerms,
    ClientPerms,
    Bans,
    MyPermissions,
}

impl Tab {
    /// What the tab shows permissions of; none for the ban list.
    fn kind(self) -> Option<Kind> {
        match self {
            Tab::Groups => Some(Kind::Server),
            Tab::ChannelGroups => Some(Kind::Channel),
            Tab::ChannelPerms => Some(Kind::ChannelPerm),
            Tab::ClientPerms => Some(Kind::ClientPerm),
            Tab::Overview | Tab::Bans | Tab::MyPermissions => None,
        }
    }

    fn glyph(self) -> &'static str {
        match self {
            Tab::Overview => icon::GLOBE,
            Tab::Groups => icon::USER_PLUS,
            Tab::ChannelGroups => icon::USER,
            Tab::ChannelPerms => icon::SPEAKER,
            Tab::ClientPerms => icon::EYE,
            Tab::MyPermissions => icon::LOCK_SIMPLE,
            Tab::Bans => icon::X,
        }
    }

    fn title(self) -> &'static str {
        match self {
            Tab::Overview => "Visão geral",
            Tab::Groups => "Grupos do servidor",
            Tab::ChannelGroups => "Grupos de canal",
            Tab::ChannelPerms => "Canais",
            Tab::ClientPerms => "Pessoas",
            Tab::MyPermissions => "Minhas permissões",
            Tab::Bans => "Banimentos",
        }
    }

    fn about(self) -> &'static str {
        match self {
            Tab::Overview => "O que todos veem ao entrar no servidor.",
            Tab::Groups => "Cargos que valem no servidor inteiro.",
            Tab::ChannelGroups => "Cargos que valem só dentro de um canal.",
            Tab::ChannelPerms => "Regras de um canal específico.",
            Tab::ClientPerms => "Regras de uma pessoa específica.",
            Tab::MyPermissions => "O que você pode fazer no canal onde está.",
            Tab::Bans => "Quem está impedido de entrar.",
        }
    }
}

/// The side navigation: a heading and the pages under it.
const NAV: [(&str, &[Tab]); 4] = [
    ("Servidor", &[Tab::Overview]),
    ("Grupos", &[Tab::Groups, Tab::ChannelGroups]),
    (
        "Permissões",
        &[Tab::ChannelPerms, Tab::ClientPerms, Tab::MyPermissions],
    ),
    ("Moderação", &[Tab::Bans]),
];
const NAV_WIDTH: f32 = 210.0;
const WINDOW_SIZE: [f32; 2] = [920.0, 600.0];
const MAX_PEOPLE: u32 = 1024;
/// Permission names offered while one is being typed.
const SUGGESTIONS: usize = 6;

/// The server's settings as the form has them.
#[derive(Clone, PartialEq, Eq)]
struct ServerDraft {
    name: String,
    welcome: String,
    max_clients: u32,
    password: String,
    remove_password: bool,
}

impl ServerDraft {
    fn of(server: &crate::protocol::ServerInfo) -> Self {
        Self {
            name: server.name.clone(),
            welcome: server.welcome_message.clone(),
            max_clients: u32::from(server.max_clients),
            password: String::new(),
            remove_password: false,
        }
    }

    /// The `server_edit` arguments: only what differs from `server`; `None`
    /// when nothing does.
    fn changes(&self, server: &crate::protocol::ServerInfo) -> Option<Value> {
        let before = Self::of(server);
        let mut args = serde_json::Map::new();
        if self.name.trim() != before.name.trim() && !self.name.trim().is_empty() {
            args.insert("name".into(), json!(self.name.trim()));
        }
        if self.welcome.trim() != before.welcome.trim() {
            args.insert("welcome_message".into(), json!(self.welcome.trim()));
        }
        if self.max_clients != before.max_clients {
            args.insert("max_clients".into(), json!(self.max_clients));
        }
        if self.remove_password {
            args.insert("password".into(), json!(""));
        } else if !self.password.is_empty() {
            args.insert("password".into(), json!(self.password));
        }
        (!args.is_empty()).then_some(Value::Object(args))
    }
}

pub(super) struct Panel {
    tab: Tab,
    /// Edits to the server's settings not yet saved.
    draft: Option<ServerDraft>,
    token: String,
    /// Narrows the list of channels or people.
    subject_filter: String,
    groups: Vec<Row>,
    group: Option<u64>,
    permissions: Vec<Row>,
    permissions_loaded: bool,
    bans: Vec<Row>,
    /// `None` until the server answered; the error when it would not.
    bans_state: Option<Result<(), String>>,
    filter: String,
    new_name: String,
    new_value: i32,
    /// The number being changed in the list, until it is sent.
    edit: Option<NumberEdit>,
    /// A dialog the window asked for; moved to `Admin::dialog` each frame.
    ask: Option<AdminDialog>,
}

/// A permission's number while it is dragged or typed. The list is drawn from
/// the server's rows every frame, so the change has to be kept apart.
struct NumberEdit {
    group: u64,
    permission: String,
    value: i32,
}

/// The number of one permission; returns the new one when the change is done
/// (the drag released, or the field left without Escape).
fn permission_number(
    ui: &mut egui::Ui,
    edit: &mut Option<NumberEdit>,
    (group, permission): (u64, &str),
    stored: i32,
    max: i32,
) -> Option<i32> {
    let mine = |e: &NumberEdit| e.group == group && e.permission == permission;
    let mut value = edit
        .as_ref()
        .filter(|e| mine(e))
        .map_or(stored, |e| e.value);
    let response = ui
        .push_id((group, permission), |ui| {
            ui.add(
                egui::DragValue::new(&mut value)
                    .range(i32::MIN..=max)
                    .clamp_existing_to_range(false),
            )
        })
        .inner;
    if response.changed() {
        *edit = Some(NumberEdit {
            group,
            permission: permission.to_owned(),
            value,
        });
    }
    if !(response.drag_stopped() || response.lost_focus()) {
        return None;
    }
    let done = edit.take_if(|e| mine(e))?.value;
    let cancelled = ui.input(|i| i.key_pressed(egui::Key::Escape));
    (done != stored && !cancelled).then_some(done)
}

struct Toast {
    text: String,
    error: bool,
    at: Instant,
}

#[derive(Default)]
pub(super) struct Admin {
    next: u64,
    pending: HashMap<String, Purpose>,
    pub dialog: Option<AdminDialog>,
    pub panel: Option<Panel>,
    toast: Option<Toast>,
    /// Permission id to name, once the server's list was read.
    catalog: HashMap<u32, String>,
    /// Permission name to the server's own description of it.
    descriptions: HashMap<String, String>,
    catalog_asked: bool,
    catalog_loaded: bool,
    own_permissions: Option<(u64, Result<Vec<Row>, String>)>,
    /// Effective values returned by `permget`; `None` means the server did
    /// not give a usable value for that permission.
    own_values: HashMap<String, Option<i32>>,
    own_requested: HashSet<String>,
    /// Our channel and channel group when those permissions were asked for.
    own_context: Option<(u64, u64)>,
}

fn field(row: &Row, key: &str) -> String {
    row.get(key).cloned().unwrap_or_default()
}

fn number(row: &Row, key: &str) -> Option<u64> {
    row.get(key).and_then(|v| v.parse().ok())
}

/// The permission number a refusal names ("missing permission Permission(24)").
fn missing_permission(raw: &str) -> Option<u32> {
    let tail = raw.split("Permission(").nth(1)?;
    tail.split(')').next()?.parse().ok()
}

impl Admin {
    fn own_value(&self, name: &str) -> Option<i32> {
        self.own_values.get(name).copied().flatten()
    }

    fn own_true(&self, name: &str) -> bool {
        self.own_value(name).is_some_and(|value| value > 0)
    }

    fn catalog_has(&self, name: &str) -> bool {
        self.catalog.values().any(|known| known == name)
    }

    /// All server-side conditions on changing a permission value, as far as
    /// they can be established from `permget`, the target's assignment list
    /// and the permission catalog. Missing data is denial, not permission.
    fn can_modify_with(
        &self,
        kind: Kind,
        permission: &str,
        needed_power: i32,
        target_loaded: bool,
    ) -> bool {
        if !self.catalog_loaded || !target_loaded {
            return false;
        }
        let Some(modify_power) = self.own_value("i_permission_modify_power") else {
            return false;
        };
        let Some(ignore) = self.own_value("b_permission_modify_power_ignore") else {
            return false;
        };
        let Some(grant) = grant_permission(permission) else {
            return false;
        };
        let grant_value = if self.catalog_has(&grant) {
            match self.own_value(&grant) {
                Some(value) => value,
                None => return false,
            }
        } else {
            0
        };
        if ignore <= 0 && modify_power < grant_value {
            return false;
        }
        let Some(own_power) = self.own_value(kind.own_gate_permission()) else {
            return false;
        };
        own_power >= needed_power
    }

    fn can_modify_permission(
        &self,
        kind: Kind,
        permission: &str,
        rows: &[Row],
        loaded: bool,
    ) -> bool {
        target_needed_power(kind, rows, loaded)
            .is_some_and(|needed| self.can_modify_with(kind, permission, needed, loaded))
    }

    fn can_group_power(&self, kind: Kind, rows: &[Row], loaded: bool) -> bool {
        let Some(needed) = target_needed_power(kind, rows, loaded) else {
            return false;
        };
        self.own_value(kind.own_gate_permission())
            .is_some_and(|own| own >= needed)
    }

    /// Plain Portuguese for a refusal, naming the permission when known.
    fn explain(&self, raw: &str) -> String {
        if raw.contains("PermissionsClientInsufficient") || raw.contains("Insufficient") {
            return match missing_permission(raw) {
                Some(id) => match self.catalog.get(&id) {
                    Some(name) => format!("Sem permissão para isso (falta {name})."),
                    None => format!("Sem permissão para isso (permissão nº {id})."),
                },
                None => "Sem permissão para isso.".to_string(),
            };
        }
        for (code, text) in [
            (
                "PrivilegeKeyInvalid",
                "Chave de privilégio inválida ou já usada.",
            ),
            ("ChannelNameInuse", "Já existe um canal com esse nome."),
            ("ChannelInvalidName", "Esse nome de canal não é válido."),
            ("ClientInvalidId", "Essa pessoa não está mais no servidor."),
            ("ChannelInvalidId", "Esse canal não existe mais."),
            (
                "ParameterInvalidSize",
                "Um dos textos é curto ou longo demais.",
            ),
        ] {
            if raw.contains(code) {
                return text.to_string();
            }
        }
        if raw.contains("not connected") || raw.contains("Not connected") {
            return "Você não está conectado.".to_string();
        }
        format!("O servidor recusou: {raw}")
    }
}

impl App {
    /// Sends one administration operation; `args` must be a JSON object.
    pub(super) fn admin_send(&mut self, purpose: Purpose, action: &'static str, args: Value) {
        if self.admin.pending.len() >= PENDING_MAX {
            self.admin.pending.clear();
        }
        let request_id = format!("adm{}", self.admin.next);
        self.admin.next += 1;
        self.admin.pending.insert(request_id.clone(), purpose);
        self.send(Command::Admin {
            session_id: self.status.session_id.clone().unwrap_or_default(),
            request_id,
            action,
            args,
        });
    }

    fn request_own_permissions(
        &mut self,
        requests: &mut Vec<(Purpose, &'static str, Value)>,
        names: impl IntoIterator<Item = String>,
    ) {
        let mut batch = Vec::new();
        for name in names {
            if name.is_empty() || self.admin.own_requested.contains(&name) || batch.contains(&name)
            {
                continue;
            }
            batch.push(name);
        }
        for chunk in batch.chunks(64) {
            let names = chunk.to_vec();
            for name in &names {
                self.admin.own_requested.insert(name.clone());
            }
            requests.push((
                Purpose::OwnPermissions {
                    names: names.clone(),
                    then: None,
                },
                "permission_get",
                json!({ "permissions": names }),
            ));
        }
    }

    fn request_own_permissions_direct(&mut self, names: &[&str]) {
        let mut requests = Vec::new();
        self.request_own_permissions(&mut requests, names.iter().map(|name| (*name).to_owned()));
        for (purpose, action, args) in requests {
            self.admin_send(purpose, action, args);
        }
    }

    fn refresh_own_permissions(&mut self) {
        self.admin.own_values.clear();
        self.admin.own_requested.clear();
        self.request_own_permissions_direct(BASE_PERMISSIONS);
    }

    fn plan_permission_write(
        &mut self,
        requests: &mut Vec<(Purpose, &'static str, Value)>,
        write: PermissionWrite,
    ) {
        if !self.admin.catalog_loaded || !write.target_loaded {
            self.toast(
                "Ainda não foi possível confirmar suas permissões para esta alteração.",
                true,
            );
            return;
        }
        let mut missing = Vec::new();
        for name in BASE_PERMISSIONS {
            if !self.admin.own_requested.contains(*name) {
                missing.push((*name).to_owned());
            }
        }
        if let Some(grant) = grant_permission(&write.permission) {
            if self.admin.catalog_has(&grant) && !self.admin.own_requested.contains(&grant) {
                missing.push(grant);
            }
        }
        if !missing.is_empty() {
            for name in &missing {
                self.admin.own_requested.insert(name.clone());
            }
            let chunks: Vec<&[String]> = missing.chunks(64).collect();
            let last = chunks.len().saturating_sub(1);
            let mut write = Some(write);
            for (index, chunk) in chunks.into_iter().enumerate() {
                let names = chunk.to_vec();
                requests.push((
                    Purpose::OwnPermissions {
                        names: names.clone(),
                        then: if index == last {
                            write.take().map(Box::new)
                        } else {
                            None
                        },
                    },
                    "permission_get",
                    json!({ "permissions": names }),
                ));
            }
            return;
        }
        self.finish_permission_write(write);
    }

    fn finish_permission_write(&mut self, write: PermissionWrite) {
        if !self.admin.can_modify_with(
            write.kind,
            &write.permission,
            write.needed_power,
            write.target_loaded,
        ) {
            self.toast(
                "Sem permissão confirmada para alterar esta permissão.",
                true,
            );
            return;
        }
        if !write.remove
            && self
                .admin
                .own_value("b_permission_modify_power_ignore")
                .unwrap_or(0)
                <= 0
            && self
                .admin
                .own_value("i_permission_modify_power")
                .is_none_or(|power| write.value > power)
        {
            self.toast("O valor pedido supera o seu poder de modificação.", true);
            return;
        }
        let mut args = json!({ "permission": write.permission });
        args[write.kind.subject_key()] = write.group.into();
        let action = if write.remove {
            write.kind.remove_permission()
        } else {
            args["value"] = write.value.into();
            if write.kind == Kind::Server {
                args["negated"] = write.negated.into();
            }
            if matches!(write.kind, Kind::Server | Kind::ClientPerm) {
                args["skip"] = write.skip.into();
            }
            write.kind.set_permission()
        };
        let text = if write.remove {
            "Permissão removida."
        } else {
            "Permissão alterada."
        };
        self.admin_send(Purpose::Edited(write.kind, write.group, text), action, args);
    }

    pub(super) fn toast(&mut self, text: impl Into<String>, error: bool) {
        self.admin.toast = Some(Toast {
            text: text.into(),
            error,
            at: Instant::now(),
        });
    }

    /// The answer to one `admin` command.
    pub(super) fn on_admin_result(
        &mut self,
        request_id: &str,
        error: Option<String>,
        rows: Vec<Row>,
    ) {
        let Some(purpose) = self.admin.pending.remove(request_id) else {
            return;
        };
        if let Purpose::OwnPermissions { names, then } = purpose {
            let failed = error.is_some();
            let mut found = HashMap::new();
            if !failed {
                for row in &rows {
                    if let (Some(name), Some(value)) = (
                        row.get("permsid"),
                        field(row, "permvalue").parse::<i32>().ok(),
                    ) {
                        found.insert(name.clone(), value);
                    }
                }
            }
            for name in names {
                let value = if failed {
                    None
                } else {
                    found.get(&name).copied()
                };
                self.admin.own_values.insert(name, value);
            }
            if let Some(write) = then {
                self.finish_permission_write(*write);
            }
            return;
        }
        if let Purpose::MyPermissions(channel) = purpose {
            self.admin.own_permissions = Some((
                channel,
                error.map_or_else(|| Ok(rows), |raw| Err(self.admin.explain(&raw))),
            ));
            return;
        }
        if let Some(raw) = error {
            let text = self.admin.explain(&raw);
            // An empty list comes back as an error on some servers.
            let empty_list = raw.contains("EmptyResultSet") || raw.contains("DatabaseEmptyResult");
            match purpose {
                Purpose::Groups(_)
                | Purpose::Catalog
                | Purpose::GroupPermissions(..)
                | Purpose::Bans
                | Purpose::DialogGroups
                | Purpose::PersonGroups(_)
                | Purpose::ChannelGroupList
                    if empty_list =>
                {
                    self.fill(purpose, Vec::new());
                }
                Purpose::Bans => {
                    if let Some(panel) = self.admin.panel.as_mut() {
                        panel.bans_state = Some(Err(text));
                    }
                }
                _ => self.toast(text, true),
            }
            return;
        }
        match purpose {
            Purpose::Done(text) => self.toast(text, false),
            Purpose::ServerSaved => {
                self.toast("Servidor atualizado.", false);
                if let Some(panel) = self.admin.panel.as_mut() {
                    panel.draft = None;
                }
            }
            Purpose::KeyUsed => {
                self.toast("Chave aceita. Suas permissões foram atualizadas.", false);
                self.refresh_own_permissions();
            }
            Purpose::Edited(kind, group, text) => {
                self.toast(text, false);
                if let Some(panel) = self.admin.panel.as_mut().filter(|p| p.group == Some(group)) {
                    panel.permissions.clear();
                    panel.permissions_loaded = false;
                }
                self.admin_send(
                    Purpose::GroupPermissions(kind, group),
                    kind.permissions(),
                    kind.subject(group),
                );
                self.refresh_own_permissions();
            }
            Purpose::GroupsChanged(kind, text) => {
                self.toast(text, false);
                self.admin_send(Purpose::Groups(kind), kind.list(), json!({}));
            }
            Purpose::MemberChanged(db_id, text) => {
                self.toast(text, false);
                self.admin_send(
                    Purpose::PersonGroups(db_id),
                    "client_server_groups",
                    json!({ "db_id": db_id }),
                );
            }
            other => self.fill(other, rows),
        }
    }

    /// Opens the channel group dialog of one person in their channel.
    pub(super) fn open_channel_group(&mut self, db_id: u64, name: String, channel: u64) {
        self.admin.dialog = Some(AdminDialog::ChannelGroup {
            db_id,
            name,
            channel,
            groups: Vec::new(),
        });
        self.admin_send(Purpose::ChannelGroupList, "channel_groups", json!({}));
        self.request_own_permissions_direct(BASE_PERMISSIONS);
    }

    /// Opens the group dialog of one person and asks for what it shows.
    pub(super) fn open_memberships(&mut self, db_id: u64, name: String) {
        self.admin.dialog = Some(AdminDialog::Memberships {
            db_id,
            name,
            groups: Vec::new(),
            member: None,
        });
        self.admin_send(Purpose::DialogGroups, "server_groups", json!({}));
        self.admin_send(
            Purpose::PersonGroups(db_id),
            "client_server_groups",
            json!({ "db_id": db_id }),
        );
        self.request_own_permissions_direct(BASE_PERMISSIONS);
    }

    fn fill(&mut self, purpose: Purpose, rows: Vec<Row>) {
        match purpose {
            Purpose::Catalog => {
                self.admin.catalog = rows
                    .iter()
                    .filter_map(|row| {
                        let id = number(row, "permid")? as u32;
                        let name = row.get("permname").or_else(|| row.get("permsid"))?;
                        Some((id, name.clone()))
                    })
                    .collect();
                self.admin.descriptions = rows
                    .iter()
                    .filter_map(|row| {
                        let name = row.get("permname").or_else(|| row.get("permsid"))?;
                        let about = row.get("permdesc").filter(|text| !text.is_empty())?;
                        Some((name.clone(), about.clone()))
                    })
                    .collect();
                self.admin.catalog_loaded = !self.admin.catalog.is_empty();
            }
            Purpose::Groups(kind) => {
                // An answer for the other kind of group arrived after a tab change.
                if let Some(panel) = self
                    .admin
                    .panel
                    .as_mut()
                    .filter(|p| p.tab.kind() == Some(kind))
                {
                    panel.groups = rows;
                    panel
                        .groups
                        .sort_by_key(|g| number(g, "sortid").unwrap_or(0));
                    // The chosen group may have just been deleted.
                    if panel.group.is_some_and(|id| {
                        !panel
                            .groups
                            .iter()
                            .any(|g| number(g, kind.id_key()) == Some(id))
                    }) {
                        panel.group = None;
                        panel.permissions.clear();
                    }
                }
            }
            Purpose::GroupPermissions(kind, group) => {
                if let Some(panel) = self
                    .admin
                    .panel
                    .as_mut()
                    .filter(|p| p.tab.kind() == Some(kind))
                {
                    if panel.group == Some(group) {
                        panel.permissions = rows;
                        panel.permissions.sort_by_key(|p| field(p, "permsid"));
                        panel.permissions_loaded = true;
                    }
                }
            }
            Purpose::Bans => {
                if let Some(panel) = self.admin.panel.as_mut() {
                    panel.bans = rows;
                    panel.bans_state = Some(Ok(()));
                }
            }
            Purpose::DialogGroups => {
                if let Some(AdminDialog::Memberships { groups, .. }) = self.admin.dialog.as_mut() {
                    // Type 1 is a regular group; templates and query groups
                    // are not assigned by hand.
                    *groups = rows
                        .into_iter()
                        .filter(|g| g.get("type").is_none_or(|t| t == "1"))
                        .collect();
                    groups.sort_by_key(|g| number(g, "sortid").unwrap_or(0));
                }
            }
            Purpose::PersonGroups(db_id) => {
                if let Some(AdminDialog::Memberships {
                    db_id: open,
                    member,
                    ..
                }) = self.admin.dialog.as_mut()
                {
                    if *open == db_id {
                        *member = Some(rows.iter().filter_map(|g| number(g, "sgid")).collect());
                    }
                }
            }
            Purpose::ChannelGroupList => {
                if let Some(AdminDialog::ChannelGroup { groups, .. }) = self.admin.dialog.as_mut() {
                    *groups = rows
                        .into_iter()
                        .filter(|g| g.get("type").is_none_or(|t| t == "1"))
                        .collect();
                    groups.sort_by_key(|g| number(g, "sortid").unwrap_or(0));
                }
            }
            Purpose::Done(_)
            | Purpose::Edited(..)
            | Purpose::GroupsChanged(..)
            | Purpose::MemberChanged(..)
            | Purpose::ServerSaved
            | Purpose::KeyUsed
            | Purpose::OwnPermissions { .. }
            | Purpose::MyPermissions(_) => {}
        }
    }

    /// The right-click menu of a channel: create a subchannel, edit, delete.
    pub(super) fn channel_menu(&mut self, response: &egui::Response, channel: &ChannelInfo) {
        self.request_own_permissions_direct(BASE_PERMISSIONS);
        let hints = channel.permission_hints.unwrap_or(0);
        let can_name = self.admin.own_true("b_channel_modify_name");
        let can_topic = self.admin.own_true("b_channel_modify_topic");
        let can_password = self.admin.own_true("b_channel_modify_password");
        let can_edit = hints & 2 != 0 && (can_name || can_topic || can_password);
        let can_create_top = self.admin.own_true("b_channel_create_permanent");
        let can_create_child = can_create_top && self.admin.own_true("b_channel_create_child");
        let can_delete = hints & 8 != 0;
        let mut chosen: Option<AdminDialog> = None;
        let mut permissions_of: Option<u64> = None;
        egui::Popup::context_menu(response).show(|ui| {
            ui.set_width(220.0);
            if menu_item(ui, icon::INFO, "Permissões do canal").clicked() {
                permissions_of = Some(channel.id);
                ui.close();
            }
            if can_create_child && menu_item(ui, icon::PLUS, "Criar subcanal").clicked() {
                chosen = Some(AdminDialog::ChannelCreate {
                    parent: Some(channel.id),
                    parent_name: Some(channel.name.clone()),
                    name: String::new(),
                    password: String::new(),
                });
                ui.close();
            }
            if can_create_top && menu_item(ui, icon::PLUS, "Criar canal no topo").clicked() {
                chosen = Some(AdminDialog::ChannelCreate {
                    parent: None,
                    parent_name: None,
                    name: String::new(),
                    password: String::new(),
                });
                ui.close();
            }
            if can_edit && menu_item(ui, icon::PENCIL, "Editar canal").clicked() {
                chosen = Some(AdminDialog::ChannelEdit {
                    id: channel.id,
                    name: channel.name.clone(),
                    topic: channel.topic.clone().unwrap_or_default(),
                    password: String::new(),
                    original_name: channel.name.clone(),
                    original_topic: channel.topic.clone().unwrap_or_default(),
                    can_name,
                    can_topic,
                    can_password,
                });
                ui.close();
            }
            // ChannelPermissionHint::Delete is specific to this channel.
            if can_delete && menu_item(ui, icon::TRASH, "Excluir canal").clicked() {
                chosen = Some(AdminDialog::ChannelDelete {
                    id: channel.id,
                    name: channel.name.clone(),
                });
                ui.close();
            }
        });
        if chosen.is_some() {
            self.admin.dialog = chosen;
        }
        if let Some(id) = permissions_of {
            self.open_permissions(Kind::ChannelPerm, id);
        }
    }

    /// Opens the groups, permissions and bans window.
    pub(super) fn open_admin_window(&mut self) {
        // A change of server group shows up nowhere else, and a question that
        // failed before deserves another try.
        if !self.admin.own_requested.is_empty() {
            self.refresh_own_permissions();
        }
        self.admin.panel = Some(Panel {
            tab: Tab::Overview,
            draft: None,
            token: String::new(),
            subject_filter: String::new(),
            groups: Vec::new(),
            group: None,
            permissions: Vec::new(),
            permissions_loaded: false,
            bans: Vec::new(),
            bans_state: None,
            filter: String::new(),
            new_name: String::new(),
            new_value: 1,
            edit: None,
            ask: None,
        });
        if !self.admin.catalog_asked {
            self.admin.catalog_asked = true;
            self.admin_send(Purpose::Catalog, "permission_list", json!({}));
        }
        self.request_own_permissions_direct(BASE_PERMISSIONS);
    }

    /// Opens the window on the permissions of one channel or person.
    pub(super) fn open_permissions(&mut self, kind: Kind, id: u64) {
        let tab = match kind {
            Kind::ChannelPerm => Tab::ChannelPerms,
            Kind::ClientPerm => Tab::ClientPerms,
            Kind::Server | Kind::Channel => return,
        };
        self.open_admin_window();
        if let Some(panel) = self.admin.panel.as_mut() {
            panel.tab = tab;
            panel.group = Some(id);
            panel.permissions.clear();
            panel.permissions_loaded = false;
        }
        self.admin_send(
            Purpose::GroupPermissions(kind, id),
            kind.permissions(),
            kind.subject(id),
        );
    }

    /// Forget everything about the server when the session ends.
    pub(super) fn admin_reset(&mut self) {
        self.admin = Admin::default();
    }

    /// Dialogs and the toast; call once per frame.
    pub(super) fn admin_ui(&mut self, ctx: &egui::Context) {
        // What we may do depends on the channel and the group in it.
        let context = self.snapshot.as_ref().and_then(|snapshot| {
            let me = snapshot.clients.iter().find(|c| c.is_self)?;
            Some((me.channel_id, me.channel_group))
        });
        if context.is_some() && context != self.admin.own_context {
            let changed = self.admin.own_context.replace(context.unwrap_or_default());
            if changed.is_some() && !self.admin.own_requested.is_empty() {
                self.refresh_own_permissions();
            }
        }
        self.admin_dialogs(ctx);
        self.admin_window(ctx);
        self.admin_toast(ctx);
    }

    fn admin_toast(&mut self, ctx: &egui::Context) {
        let Some(toast) = &self.admin.toast else {
            return;
        };
        if toast.at.elapsed() > Duration::from_secs(TOAST_SECS) {
            self.admin.toast = None;
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(500));
        let ink = if toast.error {
            theme::DANGER
        } else {
            theme::SUCCESS
        };
        egui::Area::new(egui::Id::NULL.with("admin-toast"))
            .anchor(Align2::CENTER_BOTTOM, egui::vec2(0.0, -96.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(theme::SURFACE_RAISED)
                    .stroke(Stroke::new(1.0, ink))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(16, 10))
                    .show(ui, |ui| {
                        ui.label(RichText::new(&toast.text).color(theme::TEXT));
                    });
            });
    }

    fn admin_dialogs(&mut self, ctx: &egui::Context) {
        let t = self.t;
        let Some(mut dialog) = self.admin.dialog.take() else {
            return;
        };
        // Acting on someone who is gone would hit whoever got their number.
        let gone = match &dialog {
            AdminDialog::Poke { client, name, .. }
            | AdminDialog::Kick { client, name, .. }
            | AdminDialog::Ban { client, name, .. } => self
                .snapshot
                .as_ref()
                .is_some_and(|s| !s.clients.iter().any(|c| c.id == *client && c.name == *name)),
            _ => false,
        };
        if gone {
            self.toast("A pessoa saiu do servidor.", true);
            return;
        }
        let mut keep = !ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let mut send: Option<(Purpose, &'static str, Value)> = None;
        let mut join: Option<(u64, String)> = None;
        match &mut dialog {
            AdminDialog::ChannelGroup {
                db_id,
                name,
                channel,
                groups,
            } => {
                // The server tells everyone a person's group in their channel, so
                // the choice follows the snapshot: a change shows up by itself.
                let current = self
                    .snapshot
                    .as_ref()
                    .and_then(|s| s.clients.iter().find(|c| c.db_id == *db_id))
                    .map(|c| c.channel_group);
                let add_power = self.admin.own_value("i_group_member_add_power");
                let remove_power = self.admin.own_value("i_group_member_remove_power");
                let current_remove_needed = current
                    .and_then(|id| {
                        groups
                            .iter()
                            .find(|group| number(group, "cgid") == Some(id))
                    })
                    .and_then(|group| number(group, "n_member_removep"))
                    .and_then(|value| i32::try_from(value).ok())
                    .unwrap_or(0);
                dialog_window(ctx, &format!("Grupo de {name} no canal"), |ui| {
                    ui.set_min_width(300.0);
                    if groups.is_empty() {
                        ui.label(RichText::new("Carregando…").color(theme::TEXT_3));
                    }
                    egui::ScrollArea::vertical()
                        .max_height(300.0)
                        .show(ui, |ui| {
                            for group in groups.iter() {
                                let (Some(id), label) =
                                    (number(group, "cgid"), field(group, "name"))
                                else {
                                    continue;
                                };
                                let chosen = current == Some(id);
                                let needed_add = number(group, "n_member_addp")
                                    .and_then(|value| i32::try_from(value).ok())
                                    .unwrap_or(0);
                                let allowed = add_power.is_some_and(|p| p >= needed_add)
                                    && remove_power.is_some_and(|p| p >= current_remove_needed);
                                if chosen {
                                    let _ = ui.radio(true, &label);
                                } else if allowed {
                                    if ui.radio(false, &label).clicked() {
                                        send = Some((
                                            Purpose::Done("Grupo no canal alterado."),
                                            "set_channel_group",
                                            json!({
                                                "group": id,
                                                "channel": *channel,
                                                "db_id": *db_id,
                                            }),
                                        ));
                                    }
                                } else {
                                    ui.label(format!("{label} — somente leitura"));
                                }
                            }
                        });
                    ui.add_space(12.0);
                    if theme::button(ui, "Fechar", None, Tone::Secondary, 110.0).clicked() {
                        keep = false;
                    }
                });
            }
            AdminDialog::Memberships {
                db_id,
                name,
                groups,
                member,
            } => {
                let add_power = self.admin.own_value("i_group_member_add_power");
                let remove_power = self.admin.own_value("i_group_member_remove_power");
                dialog_window(ctx, &format!("Grupos de {name}"), |ui| {
                    ui.set_min_width(300.0);
                    match member {
                        None => {
                            ui.label(RichText::new("Carregando…").color(theme::TEXT_3));
                        }
                        Some(member) => {
                            egui::ScrollArea::vertical()
                                .max_height(300.0)
                                .show(ui, |ui| {
                                    for group in groups.iter() {
                                        let (Some(id), label) =
                                            (number(group, "sgid"), field(group, "name"))
                                        else {
                                            continue;
                                        };
                                        let mut on = member.contains(&id);
                                        let needed = if on {
                                            number(group, "n_member_removep")
                                        } else {
                                            number(group, "n_member_addp")
                                        }
                                        .and_then(|value| i32::try_from(value).ok())
                                        .unwrap_or(0);
                                        let allowed = if on {
                                            remove_power.is_some_and(|p| p >= needed)
                                        } else {
                                            add_power.is_some_and(|p| p >= needed)
                                        };
                                        if !allowed {
                                            ui.label(format!(
                                                "{label}: {} (somente leitura)",
                                                if on { "sim" } else { "não" }
                                            ));
                                            continue;
                                        }
                                        if ui.checkbox(&mut on, &label).changed() {
                                            let (action, text) = if on {
                                                (
                                                    "server_group_add_client",
                                                    "Pessoa adicionada ao grupo.",
                                                )
                                            } else {
                                                (
                                                    "server_group_remove_client",
                                                    "Pessoa removida do grupo.",
                                                )
                                            };
                                            send = Some((
                                                Purpose::MemberChanged(*db_id, text),
                                                action,
                                                json!({ "group": id, "db_id": *db_id }),
                                            ));
                                        }
                                    }
                                });
                        }
                    }
                    ui.add_space(12.0);
                    if theme::button(ui, "Fechar", None, Tone::Secondary, 110.0).clicked() {
                        keep = false;
                    }
                });
            }
            AdminDialog::Poke { client, name, text } => {
                dialog_window(ctx, &format!("Cutucar {name}"), |ui| {
                    ui.label("Mensagem");
                    first_field(ui, egui::TextEdit::singleline(text));
                    ui.add_space(12.0);
                    if buttons(ui, t, "Cutucar", Tone::Primary, &mut keep) {
                        send = Some((
                            Purpose::Done("Cutucada enviada."),
                            "poke",
                            json!({ "client": *client, "message": text.trim() }),
                        ));
                    }
                });
            }
            AdminDialog::Kick {
                client,
                name,
                from_server,
                reason,
            } => {
                let title = if *from_server {
                    format!("Expulsar {name} do servidor")
                } else {
                    format!("Expulsar {name} do canal")
                };
                dialog_window(ctx, &title, |ui| {
                    ui.label("Motivo (opcional)");
                    first_field(ui, egui::TextEdit::singleline(reason));
                    ui.add_space(12.0);
                    if buttons(ui, t, "Expulsar", Tone::Danger, &mut keep) {
                        send = Some((
                            Purpose::Done("Pessoa expulsa."),
                            "kick",
                            json!({
                                "client": *client,
                                "reason": reason.trim(),
                                "from_server": *from_server,
                            }),
                        ));
                    }
                });
            }
            AdminDialog::Ban {
                client,
                name,
                choice,
                reason,
            } => {
                dialog_window(ctx, &format!("Banir {name}"), |ui| {
                    ui.label("Por quanto tempo");
                    egui::ComboBox::from_id_salt("ban-length")
                        .selected_text(BAN_CHOICES[*choice].0)
                        .show_ui(ui, |ui| {
                            for (index, (label, _)) in BAN_CHOICES.iter().enumerate() {
                                ui.selectable_value(choice, index, *label);
                            }
                        });
                    ui.add_space(8.0);
                    ui.label("Motivo (opcional)");
                    ui.add(egui::TextEdit::singleline(reason).desired_width(f32::INFINITY));
                    ui.add_space(12.0);
                    if buttons(ui, t, "Banir", Tone::Danger, &mut keep) {
                        send = Some((
                            Purpose::Done("Pessoa banida."),
                            "ban",
                            json!({
                                "client": *client,
                                "seconds": BAN_CHOICES[*choice].1,
                                "reason": reason.trim(),
                            }),
                        ));
                    }
                });
            }
            AdminDialog::ChannelCreate {
                parent,
                parent_name,
                name,
                password,
            } => {
                let title = match parent_name {
                    Some(parent) => format!("Novo canal em {parent}"),
                    None => "Novo canal".to_string(),
                };
                dialog_window(ctx, &title, |ui| {
                    ui.label("Nome");
                    first_field(ui, egui::TextEdit::singleline(name));
                    ui.add_space(8.0);
                    ui.label("Senha (opcional)");
                    ui.add(
                        egui::TextEdit::singleline(password)
                            .password(true)
                            .desired_width(f32::INFINITY),
                    );
                    ui.add_space(12.0);
                    let go = buttons(ui, t, "Criar", Tone::Primary, &mut keep);
                    if go && name.trim().is_empty() {
                        keep = true; // a channel needs a name
                    } else if go {
                        let mut args = json!({ "name": name.trim() });
                        if let Some(parent) = parent {
                            args["parent"] = json!(parent);
                        }
                        if !password.is_empty() {
                            args["password"] = json!(password);
                        }
                        send = Some((Purpose::Done("Canal criado."), "channel_create", args));
                    }
                });
            }
            AdminDialog::ChannelEdit {
                id,
                name,
                topic,
                password,
                original_name,
                original_topic,
                can_name,
                can_topic,
                can_password,
            } => {
                dialog_window(ctx, "Editar canal", |ui| {
                    if *can_name {
                        ui.label("Nome");
                        first_field(ui, egui::TextEdit::singleline(name));
                    }
                    ui.add_space(8.0);
                    if *can_topic {
                        ui.label("Tópico");
                        ui.add(egui::TextEdit::singleline(topic).desired_width(f32::INFINITY));
                    }
                    ui.add_space(8.0);
                    if *can_password {
                        ui.label("Nova senha (vazio mantém a atual)");
                        ui.add(
                            egui::TextEdit::singleline(password)
                                .password(true)
                                .desired_width(f32::INFINITY),
                        );
                    }
                    ui.add_space(12.0);
                    let go = buttons(ui, t, t.save, Tone::Primary, &mut keep);
                    if go && *can_name && name.trim().is_empty() {
                        keep = true; // a channel needs a name
                    } else if go {
                        // Nothing changed: there is nothing to ask the server.
                        if let Some(args) = channel_edit_args(
                            *id,
                            (original_name, name),
                            (original_topic, topic),
                            password,
                        ) {
                            send = Some((Purpose::Done("Canal atualizado."), "channel_edit", args));
                        }
                    }
                });
            }
            AdminDialog::ChannelDelete { id, name } => {
                dialog_window(ctx, "Excluir canal", |ui| {
                    ui.label(format!(
                        "Excluir \"{name}\" e tudo que há dentro dele? Isso não pode ser desfeito."
                    ));
                    ui.add_space(12.0);
                    if buttons(ui, t, t.delete, Tone::Danger, &mut keep) {
                        send = Some((
                            Purpose::Done("Canal excluído."),
                            "channel_delete",
                            json!({ "id": *id, "force": true }),
                        ));
                    }
                });
            }
            AdminDialog::GroupName { kind, id, name } => {
                let title = match (*kind, id.is_some()) {
                    (Kind::Channel, true) => "Renomear grupo de canal",
                    (Kind::Channel, false) => "Novo grupo de canal",
                    (_, true) => "Renomear grupo",
                    (_, false) => "Novo grupo",
                };
                dialog_window(ctx, title, |ui| {
                    ui.label("Nome");
                    first_field(ui, egui::TextEdit::singleline(name));
                    ui.add_space(12.0);
                    let go = buttons(ui, t, t.save, Tone::Primary, &mut keep);
                    if go && name.trim().is_empty() {
                        keep = true; // a group needs a name
                    } else if go {
                        send = Some(match id {
                            Some(group) => (
                                Purpose::GroupsChanged(*kind, "Grupo renomeado."),
                                kind.rename(),
                                json!({ "group": *group, "name": name.trim() }),
                            ),
                            None => (
                                Purpose::GroupsChanged(*kind, "Grupo criado."),
                                kind.create(),
                                json!({ "name": name.trim() }),
                            ),
                        });
                    }
                });
            }
            AdminDialog::GroupDelete { kind, id, name } => {
                dialog_window(ctx, "Excluir grupo", |ui| {
                    ui.label(format!(
                        "Excluir o grupo \"{name}\"? Quem está nele perde o grupo e as permissões que ele dava. Isso não pode ser desfeito."
                    ));
                    ui.add_space(12.0);
                    if buttons(ui, t, t.delete, Tone::Danger, &mut keep) {
                        send = Some((
                            Purpose::GroupsChanged(*kind, "Grupo excluído."),
                            kind.delete(),
                            json!({ "group": *id, "force": true }),
                        ));
                    }
                });
            }
            AdminDialog::JoinPassword {
                channel,
                name,
                password,
            } => {
                dialog_window(ctx, &format!("Entrar em {name}"), |ui| {
                    ui.label("Este canal tem senha.");
                    first_field(ui, egui::TextEdit::singleline(password).password(true));
                    ui.add_space(12.0);
                    if buttons(ui, t, "Entrar", Tone::Primary, &mut keep) {
                        join = Some((*channel, password.clone()));
                    }
                });
            }
        }
        if let Some((purpose, action, args)) = send {
            self.admin_send(purpose, action, args);
        }
        if let Some((channel, password)) = join {
            self.send(Command::Join {
                channel: channel.to_string(),
                password: Some(password),
            });
        }
        if keep {
            self.admin.dialog = Some(dialog);
        }
    }

    fn admin_window(&mut self, ctx: &egui::Context) {
        let Some(mut panel) = self.admin.panel.take() else {
            return;
        };
        let mut open = true;
        let mut requests: Vec<(Purpose, &'static str, Value)> = Vec::new();
        let screen = ctx.content_rect().size();
        let size = [
            WINDOW_SIZE[0].min(screen.x - 40.0),
            WINDOW_SIZE[1].min(screen.y - 80.0),
        ];
        egui::Window::new("Administração do servidor")
            .open(&mut open)
            .collapsible(false)
            .default_pos(ctx.content_rect().center() - egui::vec2(size[0], size[1]) * 0.5)
            .default_size(size)
            .max_size([1100.0, 760.0])
            .show(ctx, |ui| {
                let height = ui.available_height().max(360.0);
                ui.horizontal_top(|ui| {
                    ui.allocate_ui_with_layout(
                        egui::vec2(NAV_WIDTH, height),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.set_min_height(height);
                            self.admin_nav(ui, &mut panel, &mut requests);
                        },
                    );
                    ui.separator();
                    ui.vertical(|ui| {
                        ui.set_min_height(height);
                        ui.label(
                            RichText::new(panel.tab.title())
                                .font(FontId::new(20.0, theme::semibold()))
                                .color(theme::TEXT),
                        );
                        ui.label(RichText::new(panel.tab.about()).color(theme::TEXT_3));
                        ui.add_space(12.0);
                        match panel.tab {
                            Tab::Overview => self.overview_tab(ui, &mut panel, &mut requests),
                            Tab::Groups => {
                                self.groups_tab(ui, &mut panel, &mut requests, Kind::Server)
                            }
                            Tab::ChannelGroups => {
                                self.groups_tab(ui, &mut panel, &mut requests, Kind::Channel)
                            }
                            Tab::ChannelPerms => {
                                self.groups_tab(ui, &mut panel, &mut requests, Kind::ChannelPerm)
                            }
                            Tab::ClientPerms => {
                                self.groups_tab(ui, &mut panel, &mut requests, Kind::ClientPerm)
                            }
                            Tab::Bans => {
                                let can_remove = self.admin.own_true("b_client_ban_delete");
                                bans_tab(ui, &panel, &mut requests, can_remove)
                            }
                            Tab::MyPermissions => self.my_permissions_tab(ui, &mut requests),
                        }
                    });
                });
            });
        for (purpose, action, args) in requests {
            self.admin_send(purpose, action, args);
        }
        if let Some(dialog) = panel.ask.take() {
            self.admin.dialog = Some(dialog);
        }
        if open {
            self.admin.panel = Some(panel);
        }
    }

    fn admin_nav(
        &self,
        ui: &mut egui::Ui,
        panel: &mut Panel,
        requests: &mut Vec<(Purpose, &'static str, Value)>,
    ) {
        ui.spacing_mut().item_spacing.y = 2.0;
        for (heading, tabs) in NAV {
            ui.add_space(8.0);
            ui.label(
                RichText::new(heading)
                    .font(FontId::new(12.0, theme::semibold()))
                    .color(theme::TEXT_3),
            );
            for &tab in tabs {
                if !self.nav_item(ui, tab.glyph(), tab.title(), panel.tab == tab)
                    || panel.tab == tab
                {
                    continue;
                }
                panel.tab = tab;
                if let Some(kind) = tab.kind() {
                    // The list on screen belongs to the other kind.
                    panel.groups.clear();
                    panel.group = None;
                    panel.permissions.clear();
                    panel.permissions_loaded = false;
                    panel.subject_filter.clear();
                    if kind.is_group() {
                        requests.push((Purpose::Groups(kind), kind.list(), json!({})));
                    }
                } else if tab == Tab::Bans {
                    requests.push((Purpose::Bans, "ban_list", json!({})));
                }
            }
        }
    }

    /// The server's own settings, and redeeming a privilege key.
    fn overview_tab(
        &mut self,
        ui: &mut egui::Ui,
        panel: &mut Panel,
        requests: &mut Vec<(Purpose, &'static str, Value)>,
    ) {
        let Some((server, people, channels)) = self
            .snapshot
            .as_ref()
            .map(|s| (s.server.clone(), s.clients.len(), s.channels.len()))
        else {
            ui.label(RichText::new("Sem conexão com o servidor.").color(theme::TEXT_3));
            return;
        };
        let can_name = self.admin.own_true("b_virtualserver_modify_name");
        let can_welcome = self.admin.own_true("b_virtualserver_modify_welcomemessage");
        let can_max = self.admin.own_true("b_virtualserver_modify_maxclients");
        let can_password = self.admin.own_true("b_virtualserver_modify_password");
        egui::ScrollArea::vertical()
            .id_salt("admin-overview")
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    stat(
                        ui,
                        "Pessoas",
                        &format!("{people} de {}", server.max_clients),
                    );
                    stat(ui, "Canais", &channels.to_string());
                    stat(ui, "Versão", &server.version);
                    stat(ui, "Sistema", &server.platform);
                });
                ui.add_space(16.0);

                let mut draft = panel
                    .draft
                    .clone()
                    .unwrap_or_else(|| ServerDraft::of(&server));
                let width = ui.available_width().min(460.0);
                ui.label("Nome do servidor");
                ui.add_enabled(
                    can_name,
                    egui::TextEdit::singleline(&mut draft.name).desired_width(width),
                );
                ui.add_space(8.0);
                ui.label("Mensagem de boas-vindas");
                ui.add_enabled(
                    can_welcome,
                    egui::TextEdit::multiline(&mut draft.welcome)
                        .desired_width(width)
                        .desired_rows(3),
                );
                ui.add_space(8.0);
                ui.label("Limite de pessoas");
                ui.add_enabled(
                    can_max,
                    egui::DragValue::new(&mut draft.max_clients).range(1..=MAX_PEOPLE),
                );
                ui.add_space(8.0);
                ui.label("Nova senha (vazio mantém a atual)");
                ui.add_enabled(
                    can_password && !draft.remove_password,
                    egui::TextEdit::singleline(&mut draft.password)
                        .password(true)
                        .desired_width(width),
                );
                ui.add_enabled(
                    can_password,
                    egui::Checkbox::new(&mut draft.remove_password, "Remover a senha do servidor"),
                );
                ui.add_space(12.0);

                let changes = draft.changes(&server);
                if can_name || can_welcome || can_max || can_password {
                    ui.horizontal(|ui| {
                        ui.add_enabled_ui(changes.is_some(), |ui| {
                            if theme::button(ui, "Salvar", None, Tone::Primary, 120.0).clicked() {
                                if let Some(args) = changes.clone() {
                                    requests.push((Purpose::ServerSaved, "server_edit", args));
                                }
                            }
                            if theme::button(ui, "Desfazer", None, Tone::Secondary, 110.0).clicked()
                            {
                                draft = ServerDraft::of(&server);
                            }
                        });
                    });
                } else {
                    ui.label(
                        RichText::new("Você não tem permissão para mudar estes dados.")
                            .color(theme::TEXT_3),
                    );
                }
                panel.draft = (draft != ServerDraft::of(&server)).then_some(draft);

                ui.add_space(16.0);
                ui.separator();
                ui.add_space(10.0);
                ui.label(
                    RichText::new("Chave de privilégio").font(FontId::new(15.0, theme::semibold())),
                );
                ui.label(
                    RichText::new("Recebeu uma chave do dono do servidor? Use aqui.")
                        .color(theme::TEXT_3),
                );
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut panel.token)
                            .password(true)
                            .desired_width(width - 130.0),
                    );
                    let token = panel.token.trim().to_owned();
                    ui.add_enabled_ui(!token.is_empty(), |ui| {
                        if theme::button(ui, "Usar chave", None, Tone::Secondary, 120.0).clicked() {
                            requests.push((
                                Purpose::KeyUsed,
                                "use_token",
                                json!({ "token": token }),
                            ));
                            panel.token.clear();
                        }
                    });
                });
            });
    }

    fn my_permissions_tab(
        &self,
        ui: &mut egui::Ui,
        requests: &mut Vec<(Purpose, &'static str, Value)>,
    ) {
        let Some(me) = self.snapshot.as_ref().and_then(|snapshot| {
            snapshot
                .clients
                .iter()
                .find(|client| client.is_self && client.db_id != 0)
        }) else {
            ui.label("Sua identidade ainda não está disponível nesta sessão.");
            return;
        };
        ui.label("Permissões atribuídas para o canal atual. A consulta é somente leitura.");
        let pending = self
            .admin
            .pending
            .values()
            .any(|purpose| matches!(purpose, Purpose::MyPermissions(_)));
        if ui
            .add_enabled(!pending, egui::Button::new("Consultar permissões"))
            .clicked()
        {
            requests.push((
                Purpose::MyPermissions(me.channel_id),
                "permission_overview",
                json!({ "channel": me.channel_id, "db_id": me.db_id }),
            ));
        }
        if pending {
            ui.label("Consultando o servidor…");
            return;
        }
        let Some((_, result)) = self
            .admin
            .own_permissions
            .as_ref()
            .filter(|(channel, _)| *channel == me.channel_id)
        else {
            return;
        };
        let rows = match result {
            Ok(rows) if rows.is_empty() => {
                ui.label("O servidor não retornou atribuições.");
                return;
            }
            Ok(rows) => rows,
            Err(error) => {
                ui.label(error);
                return;
            }
        };
        egui::ScrollArea::vertical().show(ui, |ui| {
            egui::Grid::new("my-permission-assignments")
                .striped(true)
                .show(ui, |ui| {
                    for title in [
                        "Permissão",
                        "Valor",
                        "Origem",
                        "Negar",
                        "Ignorar sobreposição",
                    ] {
                        ui.strong(title);
                    }
                    ui.end_row();
                    for row in rows {
                        let id = number(row, "p").and_then(|id| u32::try_from(id).ok());
                        let name = id
                            .and_then(|id| self.admin.catalog.get(&id))
                            .cloned()
                            .unwrap_or_else(|| field(row, "p"));
                        let source = match number(row, "t") {
                            Some(0) => "Grupo do servidor",
                            Some(1) => "Usuário",
                            Some(2) => "Canal",
                            Some(3) => "Grupo do canal",
                            Some(4) => "Usuário no canal",
                            _ => "Origem desconhecida",
                        };
                        ui.label(name);
                        ui.label(field(row, "v"));
                        ui.label(source);
                        ui.label(if field(row, "n") == "1" { "Sim" } else { "—" });
                        ui.label(if field(row, "s") == "1" { "Sim" } else { "—" });
                        ui.end_row();
                    }
                });
        });
    }

    /// What the left list shows: the server's groups, or the channels or
    /// people of the snapshot. Templates and query groups (not ours to edit)
    /// are marked.
    fn subjects(&self, panel: &Panel, kind: Kind) -> Vec<(u64, String)> {
        match kind {
            Kind::Server | Kind::Channel => panel
                .groups
                .iter()
                .filter_map(|group| {
                    let id = number(group, kind.id_key())?;
                    let name = field(group, "name");
                    Some(if field(group, "type") == "1" {
                        (id, name)
                    } else {
                        (id, format!("{name} (modelo)"))
                    })
                })
                .collect(),
            Kind::ChannelPerm => self
                .snapshot
                .iter()
                .flat_map(|s| s.channels.iter().map(|c| (c.id, c.name.clone())))
                .collect(),
            Kind::ClientPerm => self
                .snapshot
                .iter()
                .flat_map(|s| s.clients.iter())
                .filter(|c| c.db_id != 0)
                .map(|c| (c.db_id, c.name.clone()))
                .collect(),
        }
    }

    fn groups_tab(
        &mut self,
        ui: &mut egui::Ui,
        panel: &mut Panel,
        requests: &mut Vec<(Purpose, &'static str, Value)>,
        kind: Kind,
    ) {
        let mut needed_names: Vec<String> = BASE_PERMISSIONS
            .iter()
            .filter(|name| !self.admin.own_requested.contains(**name))
            .map(|name| (*name).to_owned())
            .collect();
        if self.admin.catalog_loaded {
            for row in &panel.permissions {
                let name = field(row, "permsid");
                if let Some(grant) = grant_permission(&name) {
                    if self.admin.catalog_has(&grant)
                        && !self.admin.own_requested.contains(&grant)
                        && !needed_names.contains(&grant)
                    {
                        needed_names.push(grant);
                    }
                }
            }
        }
        self.request_own_permissions(requests, needed_names);
        let needed_power =
            target_needed_power(kind, &panel.permissions, panel.permissions_loaded).unwrap_or(0);
        let can_create = self.admin.own_true(kind.create_permission());
        let can_rename = kind.is_group()
            && panel.group.is_some()
            && self
                .admin
                .can_group_power(kind, &panel.permissions, panel.permissions_loaded);
        let can_delete = can_rename && self.admin.own_true(kind.delete_permission());
        let can_add_any = self.admin.own_value("i_permission_modify_power").is_some()
            && self
                .admin
                .own_value("b_permission_modify_power_ignore")
                .is_some()
            && self.admin.own_value(kind.own_gate_permission()).is_some();
        let height = ui.available_height().max(280.0);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(190.0, height),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("admin-groups")
                        .show(ui, |ui| {
                            if kind.is_group() && panel.groups.is_empty() {
                                ui.label(RichText::new("Nenhum grupo lido.").color(theme::TEXT_3));
                            }
                            let chosen = panel.group.filter(|_| kind.is_group()).and_then(|id| {
                                panel
                                    .groups
                                    .iter()
                                    .find(|g| number(g, kind.id_key()) == Some(id))
                                    // Templates and query groups are not ours to change.
                                    .filter(|g| field(g, "type") == "1")
                                    .map(|g| (id, field(g, "name")))
                            });
                            if kind.is_group() && (can_create || can_rename || can_delete) {
                                ui.horizontal(|ui| {
                                    if can_create && ui.small_button("Novo").clicked() {
                                        panel.ask = Some(AdminDialog::GroupName {
                                            kind,
                                            id: None,
                                            name: String::new(),
                                        });
                                    }
                                    if let Some((id, name)) = &chosen {
                                        if can_rename && ui.small_button("Renomear").clicked() {
                                            panel.ask = Some(AdminDialog::GroupName {
                                                kind,
                                                id: Some(*id),
                                                name: name.clone(),
                                            });
                                        }
                                        if can_delete && ui.small_button("Excluir").clicked() {
                                            panel.ask = Some(AdminDialog::GroupDelete {
                                                kind,
                                                id: *id,
                                                name: name.clone(),
                                            });
                                        }
                                    }
                                });
                            }
                            if kind.is_group() {
                                ui.separator();
                            } else {
                                ui.add(
                                    egui::TextEdit::singleline(&mut panel.subject_filter)
                                        .hint_text("Buscar")
                                        .desired_width(f32::INFINITY),
                                );
                                ui.add_space(4.0);
                            }
                            let wanted = panel.subject_filter.trim().to_lowercase();
                            for (id, label) in self.subjects(panel, kind) {
                                if !wanted.is_empty() && !label.to_lowercase().contains(&wanted) {
                                    continue;
                                }
                                if subject_row(ui, &label, panel.group == Some(id)) {
                                    panel.group = Some(id);
                                    panel.permissions.clear();
                                    panel.permissions_loaded = false;
                                    requests.push((
                                        Purpose::GroupPermissions(kind, id),
                                        kind.permissions(),
                                        kind.subject(id),
                                    ));
                                }
                            }
                        });
                },
            );
            ui.separator();
            ui.vertical(|ui| {
                ui.set_min_width(360.0);
                if panel.group.is_none() {
                    ui.label(
                        RichText::new(match kind {
                            Kind::Server | Kind::Channel => {
                                "Escolha um grupo para ver as permissões."
                            }
                            Kind::ChannelPerm => "Escolha um canal para ver as permissões.",
                            Kind::ClientPerm => "Escolha uma pessoa para ver as permissões.",
                        })
                        .color(theme::TEXT_3),
                    );
                    return;
                }
                if !self.admin.catalog_loaded || !panel.permissions_loaded {
                    ui.label(
                        RichText::new(if !self.admin.catalog_loaded {
                            "Lendo a lista de permissões do servidor…"
                        } else {
                            "Carregando as permissões deste alvo…"
                        })
                        .color(theme::TEXT_3),
                    );
                    return;
                }
                ui.label(
                    RichText::new(
                        "Edição liberada apenas para permissões confirmadas pelo servidor.",
                    )
                    .small()
                    .color(theme::TEXT_3),
                );
                ui.horizontal(|ui| {
                    ui.label("Filtrar");
                    ui.add(egui::TextEdit::singleline(&mut panel.filter).desired_width(180.0));
                });
                ui.add_space(4.0);
                let permissions = panel.permissions.clone();
                let ignore = self
                    .admin
                    .own_value("b_permission_modify_power_ignore")
                    .unwrap_or(0)
                    > 0;
                let max_value = if ignore {
                    i32::MAX
                } else {
                    self.admin
                        .own_value("i_permission_modify_power")
                        .unwrap_or(0)
                };
                let group = panel.group;
                let Some(group) = group else {
                    return;
                };
                egui::ScrollArea::vertical()
                    .id_salt("admin-perms")
                    .max_height((ui.available_height() - 110.0).max(140.0))
                    .show(ui, |ui| {
                        let filter = panel.filter.trim().to_lowercase();
                        egui::Grid::new("admin-perm-grid")
                            .num_columns(3)
                            .spacing([12.0, 6.0])
                            .show(ui, |ui| {
                                for row in &permissions {
                                    let name = field(row, "permsid");
                                    if !filter.is_empty() && !name.to_lowercase().contains(&filter)
                                    {
                                        continue;
                                    }
                                    let value = field(row, "permvalue");
                                    let parsed = value.parse::<i32>().ok();
                                    let can_edit = parsed.is_some()
                                        && self.admin.can_modify_permission(
                                            kind,
                                            &name,
                                            &panel.permissions,
                                            panel.permissions_loaded,
                                        );
                                    let negated = field(row, "permnegated") == "1";
                                    let skip = field(row, "permskip") == "1";
                                    let label = ui.label(&name);
                                    if let Some(about) = self.admin.descriptions.get(&name) {
                                        label.on_hover_text(about);
                                    }
                                    if let (true, Some(number)) = (can_edit, parsed) {
                                        if name.starts_with("b_") {
                                            let mut on = number != 0;
                                            if ui.checkbox(&mut on, "").changed() {
                                                self.plan_permission_write(
                                                    requests,
                                                    PermissionWrite {
                                                        kind,
                                                        group,
                                                        permission: name.clone(),
                                                        value: i32::from(on),
                                                        negated,
                                                        skip,
                                                        remove: false,
                                                        needed_power,
                                                        target_loaded: panel.permissions_loaded,
                                                    },
                                                );
                                            }
                                        } else {
                                            let done = permission_number(
                                                ui,
                                                &mut panel.edit,
                                                (group, &name),
                                                number,
                                                max_value,
                                            );
                                            if let Some(number) = done {
                                                self.plan_permission_write(
                                                    requests,
                                                    PermissionWrite {
                                                        kind,
                                                        group,
                                                        permission: name.clone(),
                                                        value: number,
                                                        negated,
                                                        skip,
                                                        remove: false,
                                                        needed_power,
                                                        target_loaded: panel.permissions_loaded,
                                                    },
                                                );
                                            }
                                        }
                                        if confirm_button(ui, ("permission", &name), |ui, label| {
                                            ui.small_button(label)
                                        }) {
                                            self.plan_permission_write(
                                                requests,
                                                PermissionWrite {
                                                    kind,
                                                    group,
                                                    permission: name.clone(),
                                                    value: number,
                                                    negated,
                                                    skip,
                                                    remove: true,
                                                    needed_power,
                                                    target_loaded: panel.permissions_loaded,
                                                },
                                            );
                                        }
                                    } else {
                                        ui.label(if parsed.is_some() {
                                            value
                                        } else {
                                            "Valor não informado".to_string()
                                        });
                                        ui.label(
                                            RichText::new("Somente leitura")
                                                .small()
                                                .color(theme::TEXT_3),
                                        );
                                    }
                                    ui.end_row();
                                }
                            });
                    });
                if can_add_any {
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut panel.new_name)
                                .hint_text("permissão, por exemplo b_client_ban_create")
                                .desired_width(300.0),
                        );
                        ui.add(egui::DragValue::new(&mut panel.new_value));
                        let name = panel.new_name.trim().to_lowercase();
                        let ready = !name.is_empty() && self.admin.catalog_has(&name);
                        if ui
                            .add_enabled(ready, egui::Button::new("Definir"))
                            .clicked()
                        {
                            self.plan_permission_write(
                                requests,
                                PermissionWrite {
                                    kind,
                                    group,
                                    permission: name,
                                    value: panel.new_value,
                                    negated: false,
                                    skip: false,
                                    remove: false,
                                    needed_power,
                                    target_loaded: panel.permissions_loaded,
                                },
                            );
                            panel.new_name.clear();
                        }
                    });
                    let typed = panel.new_name.trim().to_lowercase();
                    if typed.len() >= 3 && !self.admin.catalog_has(&typed) {
                        let mut found: Vec<&String> = self
                            .admin
                            .catalog
                            .values()
                            .filter(|name| name.contains(&typed))
                            .collect();
                        found.sort();
                        let mut picked = None;
                        ui.horizontal_wrapped(|ui| {
                            for name in found.into_iter().take(SUGGESTIONS) {
                                if ui.small_button(name).clicked() {
                                    picked = Some(name.clone());
                                }
                            }
                        });
                        if let Some(name) = picked {
                            panel.new_name = name;
                        }
                    }
                }
            });
        });
    }
}

fn bans_tab(
    ui: &mut egui::Ui,
    panel: &Panel,
    requests: &mut Vec<(Purpose, &'static str, Value)>,
    can_remove: bool,
) {
    if ui.button("Atualizar lista").clicked() {
        requests.push((Purpose::Bans, "ban_list", json!({})));
    }
    ui.add_space(8.0);
    let empty = match &panel.bans_state {
        None => Some("Carregando…".to_string()),
        Some(Err(error)) => Some(error.clone()),
        Some(Ok(())) if panel.bans.is_empty() => Some("Ninguém está banido.".to_string()),
        Some(Ok(())) => None,
    };
    if let Some(text) = empty {
        ui.label(RichText::new(text).color(theme::TEXT_3));
        return;
    }
    egui::ScrollArea::vertical()
        .id_salt("admin-bans")
        .show(ui, |ui| {
            for ban in &panel.bans {
                let Some(id) = number(ban, "banid") else {
                    continue;
                };
                let who = ["lastnickname", "name", "uid", "ip"]
                    .into_iter()
                    .map(|key| field(ban, key))
                    .find(|text| !text.is_empty())
                    .unwrap_or_else(|| format!("#{id}"));
                egui::Frame::new()
                    .fill(theme::SURFACE_RAISED)
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(12, 10))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.set_width((ui.available_width() - 120.0).max(160.0));
                                ui.label(
                                    RichText::new(who)
                                        .font(FontId::new(14.0, theme::semibold()))
                                        .color(theme::TEXT),
                                );
                                let reason = field(ban, "reason");
                                if !reason.is_empty() {
                                    ui.label(RichText::new(reason).color(theme::TEXT_2));
                                }
                                let mut facts = ban_length(number(ban, "duration").unwrap_or(0));
                                let by = field(ban, "invokername");
                                if !by.is_empty() {
                                    facts = format!("{facts}, por {by}");
                                }
                                ui.label(RichText::new(facts).small().color(theme::TEXT_3));
                            });
                            if can_remove
                                && confirm_button(ui, ("ban", id), |ui, label| {
                                    theme::button(ui, label, None, Tone::Secondary, 100.0)
                                })
                            {
                                requests.push((
                                    Purpose::Done("Banimento removido."),
                                    "ban_remove",
                                    json!({ "id": id }),
                                ));
                                requests.push((Purpose::Bans, "ban_list", json!({})));
                            }
                        });
                    });
                ui.add_space(6.0);
            }
        });
}

/// A button for something that cannot be undone: the first click asks, a
/// second one within a few seconds does it.
fn confirm_button(
    ui: &mut egui::Ui,
    key: impl std::hash::Hash + std::fmt::Debug,
    button: impl FnOnce(&mut egui::Ui, &str) -> egui::Response,
) -> bool {
    const WINDOW: f64 = 4.0;
    let id = egui::Id::unique(("confirm", key));
    let now = ui.input(|i| i.time);
    let armed = ui
        .data(|d| d.get_temp::<f64>(id))
        .is_some_and(|since| now - since < WINDOW);
    if !button(ui, if armed { "Confirmar?" } else { "Remover" }).clicked() {
        return false;
    }
    if armed {
        ui.data_mut(|d| d.remove::<f64>(id));
    } else {
        ui.data_mut(|d| d.insert_temp(id, now));
    }
    armed
}

/// How long a ban was set for, in words.
fn ban_length(seconds: u64) -> String {
    match seconds {
        0 => "Para sempre".to_string(),
        s if s % 86_400 == 0 => format!("Por {} dia(s)", s / 86_400),
        s if s % 3_600 == 0 => format!("Por {} hora(s)", s / 3_600),
        s => format!("Por {} min", s.div_ceil(60)),
    }
}

/// One figure about the server.
fn stat(ui: &mut egui::Ui, label: &str, value: &str) {
    egui::Frame::new()
        .fill(theme::SURFACE_RAISED)
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new(label).small().color(theme::TEXT_3));
                ui.label(
                    RichText::new(value)
                        .font(FontId::new(14.0, theme::semibold()))
                        .color(theme::TEXT),
                );
            });
        });
}

/// A full-width row of the list of groups, channels or people.
fn subject_row(ui: &mut egui::Ui, label: &str, selected: bool) -> bool {
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 30.0), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, label));
    let painter = ui.painter();
    if response.has_focus() {
        theme::focus_ring(painter, rect);
    }
    if selected {
        painter.rect_filled(rect, CornerRadius::same(6), theme::ACCENT_SOFT);
    } else if response.hovered() {
        painter.rect_filled(rect, CornerRadius::same(6), theme::SURFACE_HOVER);
    }
    let ink = if selected { theme::TEXT } else { theme::TEXT_2 };
    let text = theme::fit_text(
        painter,
        label,
        FontId::new(13.0, theme::medium()),
        ink,
        rect.width() - 16.0,
    );
    painter.galley(
        egui::pos2(rect.left() + 8.0, rect.center().y - text.size().y / 2.0),
        text,
        ink,
    );
    response.clicked()
}

/// A full-width text field that takes the keyboard when nothing else has it,
/// so a dialog can be typed into the moment it opens.
/// The `channel_edit` arguments for what the dialog changed; `None` when
/// nothing did. Unchanged fields are left out: a server may refuse an edit that
/// repeats the channel's own name.
fn channel_edit_args(
    id: u64,
    name: (&str, &str),
    topic: (&str, &str),
    password: &str,
) -> Option<Value> {
    let mut args = json!({ "id": id });
    let mut changed = false;
    if name.0.trim() != name.1.trim() {
        args["name"] = json!(name.1.trim());
        changed = true;
    }
    if topic.0.trim() != topic.1.trim() {
        args["topic"] = json!(topic.1.trim());
        changed = true;
    }
    if !password.is_empty() {
        args["password"] = json!(password);
        changed = true;
    }
    changed.then_some(args)
}

fn first_field(ui: &mut egui::Ui, field: egui::TextEdit<'_>) {
    let response = ui.add(field.desired_width(f32::INFINITY));
    if ui.memory(|m| m.focused().is_none()) {
        response.request_focus();
    }
}

/// Cancel and confirm buttons; true when confirmed. Cancel clears `keep`.
fn buttons(ui: &mut egui::Ui, t: &Strings, confirm: &str, tone: Tone, keep: &mut bool) -> bool {
    let mut confirmed = false;
    ui.horizontal(|ui| {
        if theme::button(ui, confirm, None, tone, 120.0).clicked() {
            confirmed = true;
            *keep = false;
        }
        if theme::button(ui, t.cancel, None, Tone::Secondary, 110.0).clicked() {
            *keep = false;
        }
    });
    confirmed
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Draws one number the way the list does, re-reading the stored value
    /// every frame, and returns what it would send.
    fn edited(steps: impl Fn(egui::Pos2) -> Vec<Vec<egui::Event>>) -> Option<i32> {
        let ctx = egui::Context::default();
        let mut edit = None;
        let mut sent = None;
        let mut rect = egui::Rect::NOTHING;
        let mut time = 0.0;
        let mut frame = |events: Vec<egui::Event>| {
            time += 0.05;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(400.0, 300.0),
                )),
                time: Some(time),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                let drawn = ui.scope(|ui| {
                    permission_number(ui, &mut edit, (6, "i_client_kick_power"), 50, 100)
                });
                rect = drawn.response.rect;
                sent = drawn.inner.or(sent);
            });
            output.textures_delta.clear();
            rect.center()
        };
        frame(vec![]);
        let center = frame(vec![]);
        for events in steps(center) {
            frame(events);
        }
        frame(vec![]);
        frame(vec![]);
        sent
    }

    fn mouse(pos: egui::Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    #[test]
    fn dragging_a_permission_number_sends_it() {
        let sent = edited(|at| {
            let mut steps = vec![vec![egui::Event::PointerMoved(at)], vec![mouse(at, true)]];
            steps.extend((1..=10).map(|i| {
                vec![egui::Event::PointerMoved(
                    at + egui::vec2(3.0 * i as f32, 0.0),
                )]
            }));
            steps.push(vec![mouse(at + egui::vec2(30.0, 0.0), false)]);
            steps
        });
        assert!(sent.is_some_and(|value| value > 50), "{sent:?}");
    }

    #[test]
    fn typing_a_permission_number_sends_it_and_escape_does_not() {
        let typed = |last: egui::Key| {
            edited(|at| {
                vec![
                    vec![egui::Event::PointerMoved(at)],
                    vec![mouse(at, true)],
                    vec![mouse(at, false)],
                    vec![],
                    vec![egui::Event::Text("7".into())],
                    vec![egui::Event::Text("5".into())],
                    vec![egui::Event::Key {
                        key: last,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    }],
                ]
            })
        };
        assert_eq!(typed(egui::Key::Enter), Some(75));
        assert_eq!(typed(egui::Key::Escape), None);
    }

    #[test]
    fn the_missing_permission_is_read_from_a_refusal() {
        let raw = "server rejected `servergrouppermlist`: PermissionsClientInsufficient (missing permission Permission(24))";
        assert_eq!(missing_permission(raw), Some(24));
        assert_eq!(missing_permission("boom"), None);
    }

    #[test]
    fn a_refusal_names_the_permission_when_the_list_is_known() {
        let raw = "server rejected `x`: PermissionsClientInsufficient (missing permission Permission(24))";
        let mut admin = Admin::default();
        assert!(admin.explain(raw).contains("nº 24"));
        admin
            .catalog
            .insert(24, "b_virtualserver_servergroup_permission_list".into());
        assert!(admin
            .explain(raw)
            .contains("b_virtualserver_servergroup_permission_list"));
        assert!(admin.explain("other").starts_with("O servidor recusou"));
    }

    #[test]
    fn a_channel_edit_sends_only_what_changed() {
        let only_topic = channel_edit_args(4, ("Sala", "Sala"), ("", " novo "), "").unwrap();
        assert_eq!(only_topic, json!({ "id": 4, "topic": "novo" }));
        let renamed = channel_edit_args(4, ("Sala", "Outra"), ("a", "a"), "").unwrap();
        assert_eq!(renamed, json!({ "id": 4, "name": "Outra" }));
        let locked = channel_edit_args(4, ("Sala", "Sala"), ("", ""), "s3nha").unwrap();
        assert_eq!(locked, json!({ "id": 4, "password": "s3nha" }));
        assert_eq!(channel_edit_args(4, ("Sala", "Sala "), ("", ""), ""), None);
    }

    #[test]
    fn saving_the_server_sends_only_what_changed() {
        let server = crate::protocol::ServerInfo {
            name: "Casa".into(),
            max_clients: 32,
            welcome_message: "oi".into(),
            ..Default::default()
        };
        let mut draft = ServerDraft::of(&server);
        assert_eq!(draft.changes(&server), None);
        draft.name = "  ".into();
        assert_eq!(draft.changes(&server), None, "a server keeps its name");
        draft.name = " Nova casa ".into();
        draft.max_clients = 16;
        assert_eq!(
            draft.changes(&server),
            Some(json!({ "name": "Nova casa", "max_clients": 16 }))
        );
        let mut draft = ServerDraft::of(&server);
        draft.remove_password = true;
        assert_eq!(draft.changes(&server), Some(json!({ "password": "" })));
    }

    #[test]
    fn a_ban_length_reads_in_words() {
        assert_eq!(ban_length(0), "Para sempre");
        assert_eq!(ban_length(3_600), "Por 1 hora(s)");
        assert_eq!(ban_length(604_800), "Por 7 dia(s)");
        assert_eq!(ban_length(90), "Por 2 min");
    }

    #[test]
    fn the_ban_lengths_end_with_forever() {
        assert_eq!(BAN_CHOICES[3].1, 0);
        assert!(BAN_CHOICES.windows(2).take(2).all(|w| w[0].1 < w[1].1));
    }

    #[test]
    fn permission_grant_names_follow_the_team_speak_rule() {
        assert_eq!(
            grant_permission("b_client_ban_create").as_deref(),
            Some("i_needed_modify_power_client_ban_create")
        );
        assert_eq!(
            grant_permission("i_channel_talk_power").as_deref(),
            Some("i_needed_modify_power_channel_talk_power")
        );
        assert_eq!(grant_permission("unknown"), None);
    }

    #[test]
    fn permission_editing_requires_power_grant_and_target_limits() {
        let mut admin = Admin {
            catalog_loaded: true,
            ..Admin::default()
        };
        for name in [
            "b_client_ban_create",
            "i_needed_modify_power_client_ban_create",
        ] {
            admin.catalog.insert(1, name.to_owned());
        }
        admin
            .own_values
            .insert("i_permission_modify_power".into(), Some(75));
        admin
            .own_values
            .insert("b_permission_modify_power_ignore".into(), Some(0));
        admin
            .own_values
            .insert("i_group_modify_power".into(), Some(75));
        admin
            .own_values
            .insert("i_needed_modify_power_client_ban_create".into(), Some(75));
        assert!(admin.can_modify_with(Kind::Server, "b_client_ban_create", 50, true));
        assert!(!admin.can_modify_with(Kind::Server, "b_client_ban_create", 80, true));
        assert!(!admin.can_modify_with(Kind::Server, "b_client_ban_create", 50, false));
        admin
            .own_values
            .insert("i_needed_modify_power_client_ban_create".into(), Some(80));
        assert!(!admin.can_modify_with(Kind::Server, "b_client_ban_create", 50, true));
        admin
            .own_values
            .insert("b_permission_modify_power_ignore".into(), Some(1));
        assert!(admin.can_modify_with(Kind::Server, "b_client_ban_create", 50, true));
        admin.catalog_loaded = false;
        assert!(!admin.can_modify_with(Kind::Server, "b_client_ban_create", 50, true));
    }
}
