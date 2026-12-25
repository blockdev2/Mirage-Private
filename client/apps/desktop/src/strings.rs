//! User-facing text for the desktop client.
//!
//! Every label the user can read lives here, so a second language is a second
//! table rather than a search through the views. Only Portuguese exists today.
//! Code comments stay in English.

/// Static labels. Dynamic phrases are methods so each language controls word order.
pub struct Strings {
    // Navigation and sidebar.
    pub nav_home: &'static str,
    pub nav_history: &'static str,
    pub nav_voice: &'static str,
    pub servers_heading: &'static str,
    pub favorites_selected: &'static str,
    pub add_server: &'static str,
    pub you: &'static str,
    pub available: &'static str,
    pub disconnected: &'static str,
    pub local_profile: &'static str,
    pub no_profile: &'static str,

    // Home screen.
    pub search_placeholder: &'static str,
    pub greet_morning: &'static str,
    pub greet_afternoon: &'static str,
    pub greet_evening: &'static str,
    pub launcher_title_plain: &'static str,
    pub server_password_pill: &'static str,
    pub recents_empty: &'static str,
    pub manage_profiles: &'static str,
    pub recents: &'static str,
    pub view_history: &'static str,
    pub history_title: &'static str,
    pub history_subtitle: &'static str,
    pub clear_history: &'static str,
    pub no_history_title: &'static str,
    pub no_history_body: &'static str,
    pub no_results: &'static str,
    pub no_favorites: &'static str,
    pub last_access_prefix: &'static str,
    pub time_just_now: &'static str,
    pub time_minutes: &'static str,
    pub time_hours: &'static str,
    pub time_yesterday: &'static str,
    pub time_days: &'static str,
    pub person_one: &'static str,
    pub people_other: &'static str,

    // Quick connect.
    pub use_saved_profile: &'static str,
    pub server_address: &'static str,
    pub ping_hint: &'static str,
    pub connection_title: &'static str,
    pub ping_average: &'static str,
    pub ping_last: &'static str,
    pub ping_lost: &'static str,
    pub ping_voice_delay: &'static str,
    pub voice_delay_hint: &'static str,
    pub invite_copied: &'static str,
    pub invite_hint: &'static str,
    pub monitor_title: &'static str,
    pub stream_pop_out: &'static str,
    pub stream_pop_in: &'static str,
    pub stream_popped: &'static str,
    pub stream_focus_enter: &'static str,
    pub stream_focus_exit: &'static str,
    pub voice_bitrate_custom: &'static str,
    pub monitor_hint: &'static str,
    pub address_hint: &'static str,
    pub address_empty: &'static str,
    pub address_spaces: &'static str,
    pub address_port: &'static str,
    pub use_other_nickname: &'static str,
    pub other_nickname_label: &'static str,
    pub server_password_hint: &'static str,
    pub save_to_favorites: &'static str,
    pub connect: &'static str,
    pub connecting: &'static str,
    pub busy_in_call: &'static str,
    pub need_profile: &'static str,
    pub error_banned: &'static str,
    pub error_clone: &'static str,
    pub error_password: &'static str,
    pub bridge_offline: &'static str,
    pub bridge_offline_short: &'static str,
    pub ready_to_connect: &'static str,

    // Local profiles.
    pub profile_panel_title: &'static str,
    pub profile_panel_body: &'static str,
    pub default_profile: &'static str,
    pub edit_profile: &'static str,
    pub new_profile: &'static str,
    pub profile_first_title: &'static str,
    pub profile_first_body: &'static str,
    pub nickname_label: &'static str,
    pub nickname_required: &'static str,
    pub nickname_invalid_tag: &'static str,
    pub profile_nickname_invalid: &'static str,
    pub make_default: &'static str,
    pub delete_profile: &'static str,
    pub choose_photo: &'static str,
    pub change_photo: &'static str,
    pub remove_photo: &'static str,
    pub crop_title: &'static str,
    pub crop_hint: &'static str,
    pub crop_zoom: &'static str,
    pub crop_apply: &'static str,
    pub photo_hint: &'static str,
    pub photo_picker_title: &'static str,
    pub photo_filter: &'static str,
    pub photo_too_large: &'static str,
    pub photo_unreadable: &'static str,
    pub photo_save_failed: &'static str,
    pub delete_profile_body: &'static str,
    pub delete: &'static str,
    pub clear_history_body: &'static str,
    pub remove_server_body: &'static str,
    pub clear_confirm: &'static str,
    pub create_profile: &'static str,
    pub save_failed: &'static str,

    // Menus and dialogs.
    pub menu_connect: &'static str,
    pub menu_edit: &'static str,
    pub menu_add_favorite: &'static str,
    pub menu_remove_favorite: &'static str,
    pub menu_remove_history: &'static str,
    pub menu_remove_server: &'static str,
    pub favorite_add_title: &'static str,
    pub favorite_edit_title: &'static str,
    pub favorite_name: &'static str,
    pub favorite_name_hint: &'static str,
    pub save: &'static str,
    pub cancel: &'static str,

    // Voice session.
    pub no_channel: &'static str,
    pub channel_kind: &'static str,
    pub invite: &'static str,
    pub chat_heading: &'static str,
    pub resize_chat: &'static str,
    pub resize_chat_hint: &'static str,
    pub chat_empty_title: &'static str,
    /// Divider between messages kept from before and this session's.
    pub chat_new_messages: &'static str,
    pub chat_empty_body: &'static str,
    pub chat_placeholder_prefix: &'static str,
    pub chat_send: &'static str,
    pub chat_attach: &'static str,
    pub chat_attach_sending: &'static str,
    pub chat_attach_failed: &'static str,
    pub chat_attach_no_permission: &'static str,
    pub chat_attachment_loading: &'static str,
    pub chat_attachment_unavailable: &'static str,
    pub chat_attachment_retry: &'static str,
    pub chat_file_unsaved: &'static str,
    pub chat_attachment_save: &'static str,
    pub image_open: &'static str,
    pub attachment_remove: &'static str,
    pub live_badge: &'static str,
    pub watch_stream: &'static str,
    pub stop_watching: &'static str,
    pub stream_volume: &'static str,
    pub stream_mute: &'static str,
    pub stream_unmute: &'static str,
    pub fullscreen_enter: &'static str,
    pub fullscreen_exit: &'static str,
    pub stream_connecting: &'static str,
    pub stream_refused: &'static str,
    pub stream_timeout: &'static str,
    pub stream_unsupported: &'static str,
    pub stream_network: &'static str,
    pub stream_no_decoder: &'static str,
    pub stream_ended: &'static str,
    pub chat_official_attachment: &'static str,
    pub image_copy: &'static str,
    pub image_save: &'static str,
    pub chat_web_picture: &'static str,
    pub chat_sending: &'static str,
    pub chat_reply: &'static str,
    pub chat_copy_text: &'static str,
    pub chat_cancel_reply: &'static str,
    pub chat_no_answer: &'static str,
    pub chat_rejected: &'static str,
    pub chat_offline: &'static str,
    pub cached_chat_empty: &'static str,
    pub cached_chat_hint: &'static str,
    pub saved_state_hint: &'static str,
    pub channel_double_click: &'static str,
    pub channel_connect: &'static str,
    pub channel_history: &'static str,
    pub saved_state_label: &'static str,
    pub chat_too_long: &'static str,
    pub chat_scope_server: &'static str,
    pub chat_scope_private: &'static str,
    pub chat_scope_private_to: &'static str,
    pub chat_to: &'static str,
    pub dm_unread_hint: &'static str,
    pub group_status: &'static str,
    pub idle_away_title: &'static str,
    pub idle_away_hint: &'static str,
    pub idle_away_never: &'static str,
    pub group_window: &'static str,
    pub tray_title: &'static str,
    pub tray_hint: &'static str,
    pub tray_open: &'static str,
    pub tray_quit: &'static str,
    pub tray_updates: &'static str,
    pub away_message_hint: &'static str,
    pub reconnect_cancel: &'static str,
    pub reconnect_text: &'static str,
    pub dm_answer: &'static str,
    pub dm_from_prefix: &'static str,
    pub status_away: &'static str,
    pub status_set_away: &'static str,
    pub status_set_available: &'static str,
    pub chat_to_channel: &'static str,
    pub chat_to_server: &'static str,
    pub chat_placeholder_server: &'static str,
    pub chat_placeholder_person_prefix: &'static str,
    pub user_message: &'static str,
    /// Menu: send my voice to this person only (and take them off again).
    pub user_whisper: &'static str,
    pub user_whisper_stop: &'static str,
    /// The call button while whispering: "Sussurrando para" + names.
    pub whisper_active: &'static str,
    pub chat_stop_private: &'static str,
    pub voice_connected: &'static str,
    pub push_to_talk: &'static str,
    pub mic_mute: &'static str,
    pub mic_unmute: &'static str,
    pub output_mute: &'static str,
    pub output_unmute: &'static str,
    pub share_screen: &'static str,
    pub share_stop: &'static str,
    pub share_live: &'static str,
    pub share_live_badge: &'static str,
    pub share_stop_short: &'static str,
    pub share_starting_short: &'static str,
    pub share_change: &'static str,
    pub share_start: &'static str,
    pub share_quality_restart: &'static str,
    pub share_starting: &'static str,
    pub share_watching: &'static str,
    pub share_audio: &'static str,
    pub share_audio_hint: &'static str,
    pub share_window_audio: &'static str,
    pub share_window_audio_hint: &'static str,
    pub share_quality: &'static str,
    /// Light, standard, high, max: name, size and bitrate.
    pub share_quality_levels: [&'static str; 6],
    pub share_custom_resolution: &'static str,
    pub share_pick_screen: &'static str,
    pub share_pick_window: &'static str,
    pub share_custom_fps: &'static str,
    pub share_custom_bitrate: &'static str,
    pub share_custom_audio: &'static str,
    pub share_custom_native: &'static str,
    pub share_screens: &'static str,
    pub share_windows: &'static str,
    pub share_no_window: &'static str,
    pub share_primary: &'static str,
    pub share_no_monitor: &'static str,
    pub share_unsupported: &'static str,
    pub share_capture: &'static str,
    pub share_timeout: &'static str,
    pub share_offline: &'static str,
    pub share_busy: &'static str,
    pub share_ended: &'static str,
    pub more_options: &'static str,
    pub leave_call: &'static str,
    pub brand_name: &'static str,

    // Settings window and diagnostics.
    pub settings_title: &'static str,
    pub enable_audio: &'static str,
    pub transmit_mode: &'static str,
    pub mode_voice: &'static str,
    pub mode_ptt: &'static str,
    pub mode_continuous: &'static str,
    pub vad_threshold: &'static str,
    pub vad_hint: &'static str,
    pub ptt_hint: &'static str,
    pub noise_title: &'static str,
    pub user_volume: &'static str,
    pub user_mute_local: &'static str,
    pub user_unmute_local: &'static str,
    pub user_reset_volume: &'static str,
    pub user_connection_info: &'static str,
    pub info_loss_in: &'static str,
    pub info_loss_out: &'static str,
    pub info_ping: &'static str,
    pub info_idle: &'static str,
    pub info_connected: &'static str,
    pub info_bytes_in: &'static str,
    pub info_bytes_out: &'static str,
    pub info_address: &'static str,
    pub info_hidden: &'static str,
    pub info_waiting: &'static str,
    pub info_copy: &'static str,
    pub noise_off: &'static str,
    pub noise_standard: &'static str,
    pub noise_strong: &'static str,
    pub noise_hint_off: &'static str,
    pub noise_hint_standard: &'static str,
    pub noise_hint_strong: &'static str,
    pub input: &'static str,
    pub output: &'static str,
    pub output_other_prefix: &'static str,
    pub output_unavailable: &'static str,
    pub system_default: &'static str,
    pub ptt_key: &'static str,
    pub ptt_unbound: &'static str,
    pub chat_files_channel_only: &'static str,
    pub chat_files_channel_changed: &'static str,
    pub refresh_devices: &'static str,
    pub close: &'static str,
    pub edit_name: &'static str,
    pub noise_engine_standard: &'static str,
    pub noise_engine_strong: &'static str,
    pub noise_advanced: &'static str,
    pub noise_engine_advanced: &'static str,
    pub noise_hint_advanced: &'static str,
    pub show_diagnostics: &'static str,
    pub diagnostics: &'static str,
    pub clear: &'static str,
    pub bridge_version_prefix: &'static str,

    // Settings pages and updates.
    pub page_profile: &'static str,
    pub page_audio: &'static str,
    pub page_updates: &'static str,
    pub page_about: &'static str,
    pub lead_profile: &'static str,
    pub lead_audio: &'static str,
    pub lead_updates: &'static str,
    pub lead_about: &'static str,
    pub profile_note: &'static str,
    pub group_devices: &'static str,
    pub group_voice: &'static str,
    pub group_about: &'static str,
    pub group_update_prefs: &'static str,
    pub about_version: &'static str,
    pub about_license: &'static str,
    pub about_license_value: &'static str,
    pub about_service: &'static str,
    pub upd_never_checked: &'static str,
    pub upd_chip_current: &'static str,
    pub upd_chip_checking: &'static str,
    pub upd_chip_new: &'static str,
    pub upd_chip_downloading: &'static str,
    pub upd_chip_ready: &'static str,
    pub upd_chip_failed: &'static str,
    pub upd_check_again: &'static str,
    pub upd_checking: &'static str,
    pub upd_up_to_date: &'static str,
    pub upd_download: &'static str,
    pub upd_downloading: &'static str,
    pub upd_restart: &'static str,
    pub upd_restarting: &'static str,
    pub upd_retry: &'static str,
    pub upd_failed: &'static str,
    pub upd_portable_title: &'static str,
    pub upd_portable_body: &'static str,
    pub upd_get_installer: &'static str,
    pub upd_notes: &'static str,
    pub upd_auto: &'static str,
    pub upd_auto_hint: &'static str,
    pub upd_source: &'static str,
    pub upd_source_value: &'static str,
    pub upd_restart_note: &'static str,
}

impl Strings {
    /// "Server / Voice channels" breadcrumb.
    pub fn breadcrumb(&self, server: &str) -> String {
        format!("{server} / {}", self.nav_voice)
    }

    /// "Voice channel", followed by "• topic" only when the server set a topic.
    pub fn ping_label(&self, ms: u32) -> String {
        format!("{ms} ms")
    }

    pub fn chat_replying_to(&self, author: &str) -> String {
        format!("Respondendo a {author}")
    }

    pub fn channel_subtitle(&self, topic: Option<&str>) -> String {
        match topic {
            Some(topic) => format!("{} • {topic}", self.channel_kind),
            None => self.channel_kind.to_string(),
        }
    }

    /// "N minutos", for the idle-away choices.
    pub fn minutes(&self, n: u32) -> String {
        if n == 1 {
            "1 minuto".to_string()
        } else {
            format!("{n} minutos")
        }
    }

    /// "Reconectando a <servidor> (tentativa N de M)".
    pub fn reconnecting(&self, address: &str, attempt: u32, max: u32) -> String {
        format!(
            "{} {address} (tentativa {attempt} de {max})",
            self.reconnect_text
        )
    }

    /// The chosen output refused; the sound comes out of `device`.
    pub fn output_other(&self, device: &str) -> String {
        format!("{} {device}.", self.output_other_prefix)
    }

    /// The toast of a poke.
    pub fn poked_by(&self, name: &str, message: &str) -> String {
        match message {
            "" => format!("{name} te cutucou"),
            _ => format!("{name} te cutucou: {message}"),
        }
    }

    /// How a poke reads in the conversation.
    pub fn poke_line(&self, message: &str) -> String {
        match message {
            "" => "👉 Cutucada".to_string(),
            _ => format!("👉 Cutucada: {message}"),
        }
    }

    /// The toast text for a private message from `name`.
    pub fn dm_from(&self, name: &str) -> String {
        format!("{} {name}", self.dm_from_prefix)
    }

    /// Placeholder of the composer when writing privately to `name`.
    pub fn chat_placeholder_to(&self, name: &str) -> String {
        format!("{} {name}", self.chat_placeholder_person_prefix)
    }

    /// Placeholder of the chat composer, naming the channel.
    pub fn chat_placeholder_in(&self, channel: &str) -> String {
        format!("{} {channel}", self.chat_placeholder_prefix)
    }

    /// Caption under the address field when a favorite is selected.
    pub fn selected_favorite(&self, name: &str) -> String {
        format!("{}: {name}", self.favorites_selected)
    }

    /// "Último acesso: há 5 min", from how long ago the server was used.
    pub fn last_access(&self, seconds_ago: u64) -> String {
        let when = if seconds_ago < 60 {
            self.time_just_now.to_string()
        } else if seconds_ago < 3_600 {
            self.time_minutes
                .replace("{n}", &(seconds_ago / 60).to_string())
        } else if seconds_ago < 86_400 {
            self.time_hours
                .replace("{n}", &(seconds_ago / 3_600).to_string())
        } else if seconds_ago < 2 * 86_400 {
            self.time_yesterday.to_string()
        } else {
            self.time_days
                .replace("{n}", &(seconds_ago / 86_400).to_string())
        };
        format!("{}: {when}", self.last_access_prefix)
    }

    /// "1 pessoa" / "3 pessoas", from the cached member count.
    pub fn people(&self, count: usize) -> String {
        if count == 1 {
            self.person_one.to_string()
        } else {
            self.people_other.replace("{n}", &count.to_string())
        }
    }

    /// Friendly text for the connection errors we recognise; anything else
    /// is shown as the server reported it.
    pub fn connect_error(&self, raw: &str) -> String {
        if raw.contains("ConnectFailedBanned") {
            self.error_banned.to_string()
        } else if raw.contains("ClientTooManyClonesConnected") {
            self.error_clone.to_string()
        } else if raw.to_lowercase().contains("password") {
            self.error_password.to_string()
        } else if let Some(why) = raw.strip_prefix("connection closed: ") {
            removal_text(why).unwrap_or_else(|| raw.to_string())
        } else {
            raw.to_string()
        }
    }

    pub fn bridge_version(&self, version: &str) -> String {
        format!("{} {version}", self.bridge_version_prefix)
    }

    /// "A versão 0.2.0 está disponível (12,3 MB)."
    pub fn upd_available(&self, version: &str, bytes: u64) -> String {
        format!(
            "A versão {version} está disponível ({}).",
            self.upd_size(bytes)
        )
    }

    pub fn upd_ready(&self, version: &str) -> String {
        format!("A versão {version} está pronta para instalar.")
    }

    /// "Verificado agora mesmo", "Verificado há 5 min", "… há 3 h", "… há 2 dias".
    pub fn launcher_title(&self, nickname: &str) -> String {
        format!("Para onde vamos, {nickname}?")
    }

    pub fn join_as_pill(&self, name: &str) -> String {
        format!("Entrar como {name}")
    }

    pub fn upd_checked_ago(&self, secs: u64) -> String {
        match secs {
            0..=59 => "Verificado agora mesmo".to_string(),
            60..=3599 => format!("Verificado há {} min", secs / 60),
            3600..=86399 => format!("Verificado há {} h", secs / 3600),
            _ => match secs / 86400 {
                1 => "Verificado há 1 dia".to_string(),
                days => format!("Verificado há {days} dias"),
            },
        }
    }

    pub fn upd_progress(&self, percent: u8) -> String {
        format!("{} {percent}%", self.upd_downloading)
    }

    /// Megabytes with a comma, the way the interface language writes them.
    pub fn upd_size(&self, bytes: u64) -> String {
        format!("{:.1} MB", bytes as f64 / 1_000_000.0).replace('.', ",")
    }
}

/// Portuguese (Brazil), the only language shipped for now.
pub const PT: Strings = Strings {
    nav_home: "Início",
    nav_history: "Histórico",
    nav_voice: "Canais de voz",
    servers_heading: "Servidores",
    favorites_selected: "Favorito selecionado",
    add_server: "Adicionar servidor",
    you: "Você",
    available: "Disponível",
    disconnected: "Desconectado",
    local_profile: "Perfil local",
    no_profile: "Sem perfil",

    search_placeholder: "Buscar servidor",
    greet_morning: "Bom dia",
    greet_afternoon: "Boa tarde",
    greet_evening: "Boa noite",
    launcher_title_plain: "Para onde vamos?",
    server_password_pill: "Senha",
    recents_empty: "Os servidores que você usar aparecem aqui.",
    manage_profiles: "Gerenciar perfis",
    recents: "Recentes",
    view_history: "Ver histórico",
    history_title: "Histórico",
    history_subtitle: "Servidores em que você entrou neste computador.",
    clear_history: "Limpar histórico",
    no_history_title: "Nenhuma conexão ainda",
    no_history_body: "Use a conexão rápida para entrar no primeiro servidor. Ele aparecerá aqui.",
    no_results: "Nada encontrado.",
    no_favorites: "Nenhum favorito ainda.",
    last_access_prefix: "Último acesso",
    time_just_now: "agora há pouco",
    time_minutes: "há {n} min",
    time_hours: "há {n} h",
    time_yesterday: "ontem",
    time_days: "há {n} dias",
    person_one: "1 pessoa",
    people_other: "{n} pessoas",

    use_saved_profile: "Usar o perfil salvo",
    server_address: "Endereço do servidor",
    ping_hint: "Detalhes da conexão com o servidor",
    connection_title: "Conexão",
    ping_average: "Ping médio:",
    ping_last: "Último ping:",
    ping_lost: "Pacotes perdidos:",
    ping_voice_delay: "Atraso de voz estimado:",
    voice_delay_hint: "Atraso estimado entre alguém falar e você ouvir (e vice-versa)",
    invite_copied: "Link copiado",
    invite_hint: "Copia um link que leva direto a este canal",
    monitor_title: "Ouvir meu microfone",
    stream_pop_out: "Abrir em outra janela",
    stream_pop_in: "Trazer de volta",
    stream_popped: "A transmissão está aberta em outra janela.",
    stream_focus_enter: "Expandir transmissão",
    stream_focus_exit: "Mostrar participantes",
    voice_bitrate_custom: "Outro",
    monitor_hint: "Toca sua voz já processada nos fones. Use fones para evitar eco.",
    address_hint: "servidor.exemplo.com",
    address_empty: "Informe o endereço do servidor.",
    address_spaces: "O endereço não pode ter espaços.",
    address_port: "A porta deve ser um número entre 1 e 65535.",
    use_other_nickname: "Usar outro apelido",
    other_nickname_label: "Apelido só para esta conexão",
    server_password_hint: "Só se o servidor exigir. Ela não é salva.",
    save_to_favorites: "Salvar nos favoritos",
    connect: "Conectar",
    connecting: "Conectando…",
    busy_in_call: "Você já está em uma chamada. Saia dela para conectar a outro servidor.",
    need_profile: "Crie um perfil para poder conectar.",
    error_banned: "O servidor recusou a conexão: este endereço está bloqueado no momento, \
                   normalmente por tentativas de conexão em sequência. Aguarde alguns \
                   minutos antes de tentar de novo.",
    error_clone: "Esta identidade ainda aparece conectada ao servidor, provavelmente de \
                  uma sessão que não foi encerrada. Aguarde alguns segundos e tente de novo.",
    error_password: "O servidor pediu uma senha que não foi aceita. Confira a senha e tente \
                     de novo.",
    bridge_offline: "O serviço local do Mirage não está respondendo. Feche o Mirage e abra \
                     de novo.",
    bridge_offline_short: "Serviço local offline",
    ready_to_connect: "Pronto para conectar",

    profile_panel_title: "Seu perfil neste PC",
    profile_panel_body: "Seu apelido fica salvo neste computador.",
    default_profile: "Perfil padrão",
    edit_profile: "Editar perfil",
    new_profile: "Novo perfil",
    profile_first_title: "Crie seu perfil local",
    profile_first_body: "Seu apelido fica salvo neste computador. Não é preciso criar conta.",
    nickname_label: "Apelido",
    nickname_required: "O apelido precisa ter de 3 a 30 caracteres.",
    nickname_invalid_tag: "inválido",
    profile_nickname_invalid: "O perfil salvo tem menos de 3 caracteres. Edite-o em Ajustes ou use outro apelido.",
    make_default: "Definir como perfil padrão",
    delete_profile: "Excluir perfil",
    choose_photo: "Escolher foto",
    change_photo: "Trocar foto",
    remove_photo: "Remover foto",
    crop_title: "Ajustar foto",
    crop_hint: "Arraste para posicionar e use a roda do mouse ou a barra para o zoom.",
    crop_zoom: "Zoom",
    crop_apply: "Aplicar foto",
    photo_hint: "PNG, JPG, GIF, BMP, WEBP, TIFF ou ICO. Fica salva só neste computador.",
    photo_picker_title: "Escolher foto de perfil",
    photo_filter: "Imagens",
    photo_too_large: "A imagem passa de 25 MB. Escolha um arquivo menor.",
    photo_unreadable: "Não foi possível abrir esta imagem. Escolha outro arquivo.",
    photo_save_failed: "Não foi possível salvar a foto neste computador.",
    delete_profile_body: "O perfil será removido deste computador. Favoritos e histórico \
                          continuam salvos.",
    delete: "Excluir",
    remove_server_body: "O histórico e as conversas guardadas deste servidor serão apagados deste computador.",
    clear_history_body: "O histórico será apagado deste computador. Seus favoritos não são \
                         afetados.",
    clear_confirm: "Limpar",
    create_profile: "Criar perfil",
    save_failed: "Não foi possível salvar os dados neste computador.",

    menu_connect: "Conectar",
    menu_edit: "Editar",
    menu_add_favorite: "Adicionar aos favoritos",
    menu_remove_favorite: "Remover dos favoritos",
    menu_remove_history: "Remover do histórico",
    menu_remove_server: "Remover servidor",
    favorite_add_title: "Adicionar servidor",
    favorite_edit_title: "Editar favorito",
    favorite_name: "Nome",
    favorite_name_hint: "Nome do servidor",
    save: "Salvar",
    cancel: "Cancelar",

    no_channel: "Sem canal",
    channel_kind: "Canal de voz",
    invite: "Convidar",
    chat_heading: "Conversa da sala",
    resize_chat: "Redimensionar o chat",
    resize_chat_hint: "Arraste para ajustar. Clique duas vezes para restaurar.",
    chat_empty_title: "Ainda sem mensagens",
    chat_new_messages: "Nesta sessão",
    chat_empty_body: "Comece a conversa com quem está na sala.",
    chat_placeholder_prefix: "Conversar em",
    chat_send: "Enviar mensagem",
    chat_attach: "Enviar foto, GIF ou arquivo (até 5 MB)",
    chat_attach_sending: "Enviando arquivo…",
    chat_attach_failed: "O arquivo não foi enviado. Verifique o tamanho (até 5 MB) e as permissões do servidor.",
    chat_attach_no_permission: "Este servidor não permite que você envie arquivos neste canal. Peça permissão de upload a um administrador.",
    chat_attachment_loading: "Carregando imagem…",
    chat_attachment_unavailable: "Imagem indisponível",
    chat_attachment_retry: "Tentar de novo",
    chat_file_unsaved: "Não foi possível salvar o arquivo.",
    chat_attachment_save: "Salvar arquivo",
    image_open: "Abrir imagem",
    attachment_remove: "Remover anexo",
    live_badge: "AO VIVO",
    watch_stream: "Assistir",
    stop_watching: "Parar de assistir",
    stream_volume: "Volume da transmissão",
    stream_mute: "Silenciar transmissão",
    stream_unmute: "Reativar som da transmissão",
    fullscreen_enter: "Tela cheia",
    fullscreen_exit: "Sair da tela cheia (Esc)",
    stream_connecting: "Conectando à transmissão…",
    stream_refused: "A transmissão recusou o pedido.",
    stream_timeout: "A transmissão não respondeu.",
    stream_unsupported: "Formato de vídeo não suportado.",
    stream_network: "Não foi possível conectar à transmissão (rede bloqueada?).",
    stream_no_decoder: "Seu Windows não tem decodificador H.264.",
    stream_ended: "A transmissão terminou.",
    chat_official_attachment: "Enviado pelo TeamSpeak oficial (myTeamSpeak). O Mirage ainda não abre esses anexos.",
    image_copy: "Copiar imagem",
    image_save: "Salvar imagem",
    chat_web_picture: "Imagem da web (abrir no navegador)",
    chat_sending: "Enviando…",
    chat_reply: "Responder",
    chat_copy_text: "Copiar texto",
    chat_cancel_reply: "Cancelar resposta",
    chat_no_answer: "O servidor não respondeu. A mensagem pode não ter chegado.",
    chat_rejected: "O servidor recusou a mensagem.",
    chat_offline: "Sem conexão com o servidor.",
    cached_chat_empty: "Nenhuma mensagem salva neste canal.",
    cached_chat_hint: "Histórico salvo, somente leitura. Conecte para conversar.",
    saved_state_hint: "Último estado salvo. Conecte para atualizar.",
    channel_double_click: "Clique duas vezes para conectar neste canal",
    channel_connect: "Conectar neste canal",
    channel_history: "Ver histórico do chat",
    saved_state_label: "Estado salvo",
    chat_too_long: "Mensagem longa demais. O limite é de 1024 bytes.",
    chat_scope_server: "servidor",
    chat_scope_private: "privado",
    chat_scope_private_to: "privado para",
    chat_to: "Para",
    dm_unread_hint: "Mensagens privadas não lidas",
    group_status: "Status",
    idle_away_title: "Ficar ausente sozinho",
    idle_away_hint: "Depois de um tempo sem usar o teclado nem o mouse. Você volta ao mexer neles.",
    idle_away_never: "Nunca",
    group_window: "Janela",
    tray_title: "Fechar minimiza para a bandeja",
    tray_hint: "O X esconde o Mirage ao lado do relógio e a chamada continua. Para sair, clique com o botão direito no ícone e escolha \"Fechar Mirage\".",
    tray_open: "Abrir Mirage",
    tray_quit: "Fechar Mirage",
    tray_updates: "Procurar atualizações",
    away_message_hint: "Mensagem (opcional)",
    reconnect_cancel: "Cancelar",
    reconnect_text: "Reconectando a",
    dm_answer: "Responder",
    dm_from_prefix: "Mensagem privada de",
    status_away: "Ausente",
    status_set_away: "Ficar ausente",
    status_set_available: "Ficar disponível",
    chat_to_channel: "Canal",
    chat_to_server: "Todo o servidor",
    chat_placeholder_server: "Conversar com todo o servidor",
    chat_placeholder_person_prefix: "Mensagem privada para",
    user_message: "Mensagem privada",
    user_whisper: "Sussurrar para esta pessoa",
    user_whisper_stop: "Parar de sussurrar para ela",
    whisper_active: "Sussurrando para",
    chat_stop_private: "Voltar para o canal",
    voice_connected: "Voz conectada",
    push_to_talk: "Push-to-talk",
    mic_mute: "Silenciar microfone",
    mic_unmute: "Ativar microfone",
    output_mute: "Silenciar áudio",
    output_unmute: "Ativar áudio",
    share_screen: "Compartilhar tela",
    share_stop: "Parar compartilhamento",
    share_live: "Compartilhando",
    share_live_badge: "AO VIVO",
    share_stop_short: "Parar",
    share_starting_short: "INICIANDO",
    share_change: "Trocar tela",
    share_start: "Compartilhar",
    share_quality_restart: "Trocar a qualidade reinicia a transmissão por um instante.",
    share_starting: "Iniciando compartilhamento…",
    share_watching: "assistindo",
    share_audio: "Enviar o som do computador",
    share_audio_hint: "Tudo que toca no computador, menos o próprio Mirage, vai junto com a transmissão, separado do seu microfone: sai mesmo quando você não fala.",
    share_quality: "Qualidade",
    share_quality_levels: [
        "Leve · 720p 30 fps · 1,5 Mbps",
        "Padrão · 720p 30 fps · 3 Mbps",
        "Alta · 1080p 30 fps · 6 Mbps",
        "Máxima · 1080p 60 fps · 9 Mbps",
        "Original · resolução da tela até 4K · 60 fps · 20 Mbps",
        "Personalizado · resolução, FPS e taxa de bits à sua escolha",
    ],
    share_custom_resolution: "Resolução",
    share_window_audio: "Enviar só o som desta janela",
    share_window_audio_hint: "Vai junto só o som do programa dono da janela; num navegador, isso inclui as outras abas. Janelas do Explorador de Arquivos vão sem som.",
    share_pick_screen: "Escolha uma tela.",
    share_pick_window: "Escolha uma janela.",
    share_custom_fps: "FPS",
    share_custom_bitrate: "Taxa de bits",
    share_custom_audio: "Som (kbps)",
    share_custom_native: "Original",
    share_screens: "Telas",
    share_windows: "Janelas",
    share_no_window: "Nenhuma janela aberta.",
    share_primary: "(principal)",
    share_no_monitor: "Nenhuma tela encontrada.",
    share_unsupported: "Este computador não tem codificador H.264 por hardware.",
    share_capture: "Não foi possível capturar a tela.",
    share_timeout: "O servidor não confirmou o compartilhamento.",
    share_offline: "Conecte-se a um servidor para compartilhar.",
    share_busy: "O compartilhamento anterior ainda está encerrando. Tente de novo.",
    share_ended: "O compartilhamento terminou.",
    more_options: "Mais opções",
    leave_call: "Sair da chamada",
    brand_name: "Mirage",

    settings_title: "Ajustes",
    enable_audio: "Ativar áudio",
    transmit_mode: "Modo de transmissão",
    mode_voice: "Ativação por voz",
    mode_ptt: "Push-to-talk",
    mode_continuous: "Contínuo",
    vad_threshold: "Sensibilidade do microfone",
    vad_hint: "Fale normalmente: a barra deve passar da marca só quando você fala.",
    noise_title: "Redução de ruído",
    user_volume: "Volume do usuário",
    user_mute_local: "Silenciar para mim",
    user_unmute_local: "Voltar a ouvir",
    user_reset_volume: "Restaurar 100%",
    user_connection_info: "Informações de conexão",
    info_loss_in: "Perda de pacote (recebimento)",
    info_loss_out: "Perda de pacote (saída)",
    info_ping: "Ping",
    info_idle: "Tempo ocioso",
    info_connected: "Conectado há",
    info_bytes_in: "Bytes recebidos",
    info_bytes_out: "Bytes enviados",
    info_address: "Endereço IP",
    info_hidden: "Oculto pelo servidor",
    info_waiting: "Aguardando o servidor…",
    info_copy: "Copiar endereço",
    noise_off: "Desligada",
    noise_standard: "Padrão",
    noise_strong: "Forte",
    noise_hint_off: "O som do microfone vai sem tratamento.",
    noise_hint_standard: "Remove ruído constante: ventilador, chiado, zumbido, trânsito.",
    noise_hint_strong: "Também corta o que não é voz: teclado, cliques do mouse e respiração.",
    ptt_hint: "Tecla segurada para falar, por exemplo F13, V ou Mouse4.",
    input: "Microfone",
    output: "Saída de áudio",
    output_other_prefix: "A saída escolhida não abriu (pode estar em uso por outro programa). O som está saindo em",
    output_unavailable: "Nenhuma saída de áudio abriu: você não vai ouvir ninguém. Escolha outra em Ajustes, Áudio.",
    system_default: "Padrão do sistema",
    ptt_key: "Tecla push-to-talk",
    ptt_unbound: "Tecla não reconhecida: o microfone fica fechado.",
    chat_files_channel_only: "Arquivos vão só para o canal. Escolha o canal ou remova os arquivos.",
    chat_files_channel_changed: "Você mudou de canal: os arquivos que faltavam não foram enviados.",
    refresh_devices: "Atualizar dispositivos",
    close: "Fechar",
    edit_name: "Editar nome",
    noise_engine_standard: "RNNoise",
    noise_engine_strong: "RNNoise + corte de voz",
    noise_advanced: "Avançada",
    noise_engine_advanced: "DPDFNet",
    noise_hint_advanced:
        "Rede neural que separa a voz do resto. Limpa melhor e usa mais processador.",
    show_diagnostics: "Mostrar diagnóstico",
    diagnostics: "Diagnóstico",
    clear: "Limpar",
    bridge_version_prefix: "Bridge",

    page_profile: "Perfil",
    page_audio: "Áudio",
    page_updates: "Atualizações",
    page_about: "Sobre",
    lead_profile: "Como você aparece para as outras pessoas.",
    lead_audio: "Dispositivos, quando o microfone transmite e como a sua voz é tratada.",
    lead_updates: "Mantenha o Mirage em dia.",
    lead_about: "A versão que você está usando e as ferramentas para investigar um problema.",
    profile_note: "Seu nome e sua foto ficam salvos neste computador e vão para o servidor quando você entra.",
    group_devices: "Dispositivos",
    group_voice: "Sua voz",
    group_about: "Esta versão",
    group_update_prefs: "Preferências",
    about_version: "Versão do Mirage",
    about_license: "Licença",
    about_license_value: "MIT, código aberto",
    about_service: "Serviço local",
    upd_never_checked: "Ainda não procurou atualizações",
    upd_chip_current: "Atualizado",
    upd_chip_checking: "Procurando",
    upd_chip_new: "Nova versão",
    upd_chip_downloading: "Baixando",
    upd_chip_ready: "Pronta",
    upd_chip_failed: "Falhou",
    upd_check_again: "Procurar de novo",
    upd_checking: "Procurando…",
    upd_up_to_date: "Você já está na versão mais recente.",
    upd_download: "Baixar atualização",
    upd_downloading: "Baixando…",
    upd_restart: "Reiniciar e atualizar",
    upd_restarting: "Reiniciando…",
    upd_retry: "Tentar de novo",
    upd_failed: "Não foi possível concluir. Sua versão atual continua intacta.",
    upd_portable_title: "Esta cópia não foi instalada",
    upd_portable_body: "O Mirage só se atualiza sozinho quando é instalado pelo instalador. Esta é uma cópia portátil: baixe o instalador para receber atualizações.",
    upd_get_installer: "Abrir a página de downloads",
    upd_notes: "Novidades",
    upd_auto: "Atualizar automaticamente",
    upd_auto_hint: "Procura versões novas na página de lançamentos do Mirage no GitHub, baixa sozinho e instala na próxima vez que o Mirage abrir. Desligada, só procura quando você pedir.",
    upd_source: "Origem",
    upd_source_value: "Lançamentos públicos do Mirage no GitHub",
    upd_restart_note: "O Mirage fecha e abre de novo sozinho, encerrando a chamada em que você estiver. Se preferir, a versão nova entra na próxima vez que abrir o Mirage.",
};

/// Why the server ended our session (the bridge's English wording) in Portuguese.
fn removal_text(why: &str) -> Option<String> {
    let who = |prefix: &str| why.strip_prefix(prefix).map(|name| name.trim().to_string());
    if let Some(name) = who("kicked from the server by ") {
        Some(format!("Você foi expulso do servidor por {name}."))
    } else if why == "kicked from the server" {
        Some("Você foi expulso do servidor.".to_string())
    } else if let Some(name) = who("banned from the server by ") {
        Some(format!("Você foi banido do servidor por {name}."))
    } else if why == "banned from the server" {
        Some("Você foi banido do servidor.".to_string())
    } else if why == "the server shut down" {
        Some("O servidor foi encerrado.".to_string())
    } else if why == "the connection timed out" {
        Some("A conexão com o servidor caiu.".to_string())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::PT;

    #[test]
    fn last_access_uses_the_right_unit() {
        assert_eq!(PT.last_access(10), "Último acesso: agora há pouco");
        assert_eq!(PT.last_access(5 * 60), "Último acesso: há 5 min");
        assert_eq!(PT.last_access(3 * 3_600), "Último acesso: há 3 h");
        assert_eq!(PT.last_access(30 * 3_600), "Último acesso: ontem");
        assert_eq!(PT.last_access(4 * 86_400), "Último acesso: há 4 dias");
    }

    #[test]
    fn a_removal_by_the_server_is_explained() {
        assert_eq!(
            PT.connect_error("connection closed: kicked from the server by Ana"),
            "Você foi expulso do servidor por Ana."
        );
        assert_eq!(
            PT.connect_error("connection closed: banned from the server"),
            "Você foi banido do servidor."
        );
        assert_eq!(
            PT.connect_error("connection closed: the server shut down"),
            "O servidor foi encerrado."
        );
        // Anything else stays as reported.
        assert_eq!(PT.connect_error("connection closed"), "connection closed");
    }

    #[test]
    fn password_errors_are_translated() {
        assert_eq!(PT.connect_error("wrong Password"), PT.error_password);
        assert_eq!(PT.connect_error("boom"), "boom");
        assert_eq!(
            PT.connect_error(
                "handshake failed: Server refused connection: ClientTooManyClonesConnected"
            ),
            PT.error_clone
        );
    }
}
