use crate::config::{ACCENT, BORDER, DIM, TEXT};
use crate::events::Event;

use ratatui::{
    DefaultTerminal, Frame,
    crossterm::event::{self, Event as TermEvent, KeyCode, KeyEvent, KeyEventKind, KeyModifiers},
    layout::{Alignment, Constraint, Layout, Margin, Position, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{
        Block, BorderType, Borders, List, ListItem, ListState, Padding, Paragraph, Scrollbar,
        ScrollbarOrientation, ScrollbarState, Wrap,
    },
};
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const SIDEBAR_WIDTH: u16 = 24;
const MENU_ITEMS: usize = 3; // Direct Chat, Group Chat, Quit
const TYPING_THROTTLE: Duration = Duration::from_secs(2);
const TYPING_TTL: Duration = Duration::from_secs(4);

/// Commands sent FROM the UI TO your logic in `main.rs`.
pub enum UiCommand {
    /// Sent once when a valid username is chosen (or immediately if passed via CLI arg).
    SetUsername { username: String },
    /// User pressed Enter with a peer selected in Direct Chat.
    SendMessage { to: String, ip: IpAddr, text: String },
    /// User created a new group or joined an existing one by its unique code.
    JoinGroup { group: String },
    /// User ran `/leave` inside a group chat.
    LeaveGroup { group: String },
    /// User pressed Enter inside a Group Chat.
    SendGroupMessage { group: String, text: String },
    /// Throttled typing indicator (`to_ip` for Direct Chat, `group` for Group Chat).
    Typing {
        to_ip: Option<IpAddr>,
        group: Option<String>,
        active: bool,
    },
    /// User exited (`Esc` on Menu, `Ctrl+C`, or `/quit`).
    Quit,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Screen {
    Username,
    Menu,
    DirectChat,
    GroupLobby,
    GroupChat,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LobbyMode {
    Browse,
    Create,
    Join,
}

#[derive(Clone)]
struct PeerEntry {
    name: String,
    ip: IpAddr,
    unread: usize,
}

#[derive(Clone)]
struct GroupEntry {
    /// Local display name (set when creating a group).
    name: Option<String>,
    /// Unique 4-digit numeric group code sent on the wire (e.g. `4829`).
    code: String,
    unread: usize,
}

impl GroupEntry {
    fn display_name(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.code)
    }
}

enum MsgKind {
    Me,
    Peer(String),
    System,
}

struct ChatMessage {
    kind: MsgKind,
    text: String,
}

struct TextInput {
    value: String,
    /// Cursor position measured in Unicode scalar values (chars), never bytes.
    cursor: usize,
}

impl TextInput {
    fn new() -> Self {
        Self {
            value: String::new(),
            cursor: 0,
        }
    }

    fn clear(&mut self) {
        self.value.clear();
        self.cursor = 0;
    }

    fn byte_index(&self) -> usize {
        self.value
            .char_indices()
            .nth(self.cursor)
            .map(|(idx, _)| idx)
            .unwrap_or(self.value.len())
    }

    fn insert(&mut self, c: char) {
        let idx = self.byte_index();
        self.value.insert(idx, c);
        self.cursor += 1;
    }

    fn backspace(&mut self) {
        if self.cursor == 0 {
            return;
        }
        self.cursor -= 1;
        let idx = self.byte_index();
        self.value.remove(idx);
    }

    fn delete(&mut self) {
        let len = self.value.chars().count();
        if self.cursor >= len {
            return;
        }
        let idx = self.byte_index();
        self.value.remove(idx);
    }

    fn move_left(&mut self) {
        self.cursor = self.cursor.saturating_sub(1);
    }

    fn move_right(&mut self) {
        let len = self.value.chars().count();
        if self.cursor < len {
            self.cursor += 1;
        }
    }

    fn move_home(&mut self) {
        self.cursor = 0;
    }

    fn move_end(&mut self) {
        self.cursor = self.value.chars().count();
    }

    fn take_trimmed(&mut self) -> String {
        let trimmed = self.value.trim().to_string();
        self.clear();
        trimmed
    }

    fn visible_slice(&self, max_width: usize) -> (String, usize) {
        let chars: Vec<char> = self.value.chars().collect();
        let window_start = if self.cursor >= max_width && max_width > 0 {
            self.cursor - max_width + 1
        } else {
            0
        };
        let text: String = chars
            .iter()
            .skip(window_start)
            .take(max_width)
            .collect();
        (text, self.cursor - window_start)
    }

    fn handle_edit_key(&mut self, key: KeyEvent) -> bool {
        match key.code {
            KeyCode::Backspace => {
                self.backspace();
                true
            }
            KeyCode::Delete => {
                self.delete();
                true
            }
            KeyCode::Left => {
                self.move_left();
                true
            }
            KeyCode::Right => {
                self.move_right();
                true
            }
            KeyCode::Home => {
                self.move_home();
                true
            }
            KeyCode::End => {
                self.move_end();
                true
            }
            KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.insert(c);
                true
            }
            _ => false,
        }
    }
}

struct App {
    screen: Screen,
    username: String,
    username_input: TextInput,
    username_error: Option<String>,
    menu_selected: usize,
    // Direct chat state
    peers: Vec<PeerEntry>,
    conversations: HashMap<String, Vec<ChatMessage>>,
    system_log: Vec<ChatMessage>,
    selected_peer: usize,
    chat_input: TextInput,
    // Group chat state
    lobby_mode: LobbyMode,
    lobby_selected: usize,
    lobby_input: TextInput,
    lobby_error: Option<String>,
    groups: Vec<GroupEntry>,
    group_conversations: HashMap<String, Vec<ChatMessage>>,
    selected_group: usize,
    group_input: TextInput,
    // Typing indicators
    last_typing_sent: Option<Instant>,
    dm_typing: HashMap<String, Instant>,
    group_typing: HashMap<String, HashMap<String, Instant>>,
    // Shared scroll offset (lines scrolled UP from bottom)
    scroll_from_bottom: usize,
    should_quit: bool,
    cmd_tx: Sender<UiCommand>,
}

impl App {
    fn new(initial_username: Option<String>, cmd_tx: Sender<UiCommand>) -> Self {
        let mut screen = Screen::Username;
        let mut username = String::new();
        let mut username_error = None;

        if let Some(arg) = initial_username {
            let trimmed = arg.trim();
            match validate_username(trimmed) {
                Ok(()) => {
                    username = trimmed.to_string();
                    screen = Screen::Menu;
                    let _ = cmd_tx.send(UiCommand::SetUsername {
                        username: username.clone(),
                    });
                }
                Err(msg) => {
                    username_error = Some(msg.to_string());
                }
            }
        }

        Self {
            screen,
            username,
            username_input: TextInput::new(),
            username_error,
            menu_selected: 0,
            peers: Vec::new(),
            conversations: HashMap::new(),
            system_log: vec![ChatMessage {
                kind: MsgKind::System,
                text: "Waiting for peers on your local network… Type /help for commands."
                    .to_string(),
            }],
            selected_peer: 0,
            chat_input: TextInput::new(),
            lobby_mode: LobbyMode::Browse,
            lobby_selected: 0,
            lobby_input: TextInput::new(),
            lobby_error: None,
            groups: Vec::new(),
            group_conversations: HashMap::new(),
            selected_group: 0,
            group_input: TextInput::new(),
            last_typing_sent: None,
            dm_typing: HashMap::new(),
            group_typing: HashMap::new(),
            scroll_from_bottom: 0,
            should_quit: false,
            cmd_tx,
        }
    }

    fn total_dm_unread(&self) -> usize {
        self.peers.iter().map(|p| p.unread).sum()
    }

    fn total_group_unread(&self) -> usize {
        self.groups.iter().map(|g| g.unread).sum()
    }

    fn lobby_item_count(&self) -> usize {
        // joined groups + Create + Join + Back
        self.groups.len() + 3
    }

    fn active_peer(&self) -> Option<&PeerEntry> {
        self.peers.get(self.selected_peer)
    }

    fn active_peer_name(&self) -> Option<&str> {
        self.active_peer().map(|p| p.name.as_str())
    }

    fn active_group(&self) -> Option<&GroupEntry> {
        self.groups.get(self.selected_group)
    }

    fn active_group_code(&self) -> Option<&str> {
        self.active_group().map(|g| g.code.as_str())
    }

    fn push_dm(&mut self, peer_name: &str, kind: MsgKind, text: String) {
        self.conversations
            .entry(peer_name.to_string())
            .or_default()
            .push(ChatMessage { kind, text });
    }

    fn push_group_msg(&mut self, code: &str, kind: MsgKind, text: String) {
        self.group_conversations
            .entry(code.to_string())
            .or_default()
            .push(ChatMessage { kind, text });
    }

    fn push_system_active(&mut self, text: impl Into<String>) {
        let text = text.into();
        match self.screen {
            Screen::GroupChat => {
                if let Some(code) = self.active_group_code().map(str::to_string) {
                    self.push_group_msg(&code, MsgKind::System, text);
                } else {
                    self.system_log.push(ChatMessage {
                        kind: MsgKind::System,
                        text,
                    });
                }
            }
            _ => {
                if let Some(name) = self.active_peer_name().map(str::to_string) {
                    self.push_dm(&name, MsgKind::System, text);
                } else {
                    self.system_log.push(ChatMessage {
                        kind: MsgKind::System,
                        text,
                    });
                }
            }
        }
    }

    fn clear_active_dm_unread(&mut self) {
        if self.screen == Screen::DirectChat {
            if let Some(peer) = self.peers.get_mut(self.selected_peer) {
                peer.unread = 0;
            }
        }
    }

    fn clear_active_group_unread(&mut self) {
        if self.screen == Screen::GroupChat {
            if let Some(group) = self.groups.get_mut(self.selected_group) {
                group.unread = 0;
            }
        }
    }

    fn select_peer_index(&mut self, idx: usize) {
        if self.peers.is_empty() {
            self.selected_peer = 0;
        } else {
            self.selected_peer = idx.min(self.peers.len() - 1);
        }
        self.scroll_from_bottom = 0;
        self.clear_active_dm_unread();
    }

    fn select_prev_peer(&mut self) {
        if self.peers.is_empty() {
            return;
        }
        if self.selected_peer == 0 {
            self.select_peer_index(self.peers.len() - 1);
        } else {
            self.select_peer_index(self.selected_peer - 1);
        }
    }

    fn select_next_peer(&mut self) {
        if self.peers.is_empty() {
            return;
        }
        let next = (self.selected_peer + 1) % self.peers.len();
        self.select_peer_index(next);
    }

    fn select_group_index(&mut self, idx: usize) {
        if self.groups.is_empty() {
            self.selected_group = 0;
        } else {
            self.selected_group = idx.min(self.groups.len() - 1);
        }
        self.scroll_from_bottom = 0;
        self.clear_active_group_unread();
    }

    fn select_prev_group(&mut self) {
        if self.groups.is_empty() {
            return;
        }
        if self.selected_group == 0 {
            self.select_group_index(self.groups.len() - 1);
        } else {
            self.select_group_index(self.selected_group - 1);
        }
    }

    fn select_next_group(&mut self) {
        if self.groups.is_empty() {
            return;
        }
        let next = (self.selected_group + 1) % self.groups.len();
        self.select_group_index(next);
    }

    fn open_or_join_group(&mut self, code: String, name: Option<String>) {
        let idx = if let Some(pos) = self.groups.iter().position(|g| g.code == code) {
            pos
        } else {
            let notice = match &name {
                Some(n) => format!("Group \"{n}\" created! Share this code so others can join: {code}"),
                None => format!("Joined group {code}. Waiting for messages…"),
            };
            self.groups.push(GroupEntry {
                name,
                code: code.clone(),
                unread: 0,
            });
            self.push_group_msg(&code, MsgKind::System, notice);
            let _ = self.cmd_tx.send(UiCommand::JoinGroup { group: code });
            self.groups.len() - 1
        };

        self.lobby_mode = LobbyMode::Browse;
        self.lobby_error = None;
        self.lobby_input.clear();
        self.screen = Screen::GroupChat;
        self.select_group_index(idx);
    }

    fn apply_event(&mut self, ev: Event) {
        match ev {
            Event::PeerOnline { name, ip } => {
                if let Some(existing) = self.peers.iter_mut().find(|p| p.name == name) {
                    existing.ip = ip;
                } else {
                    let was_empty = self.peers.is_empty();
                    self.peers.push(PeerEntry {
                        name: name.clone(),
                        ip,
                        unread: 0,
                    });
                    self.push_dm(&name, MsgKind::System, format!("{name} ({ip}) is online."));
                    if was_empty {
                        self.select_peer_index(0);
                    }
                }
            }
            Event::PeerOffline { name } => {
                self.peers.retain(|p| p.name != name);
                self.dm_typing.remove(&name);
                for members in self.group_typing.values_mut() {
                    members.remove(&name);
                }
                self.push_dm(&name, MsgKind::System, format!("{name} went offline."));
                self.select_peer_index(self.selected_peer);
            }
            Event::MessageReceived { from, msg } => {
                self.dm_typing.remove(&from);
                let is_known = self.peers.iter().any(|p| p.name == from);
                if is_known {
                    self.push_dm(&from, MsgKind::Peer(from.clone()), msg);
                    let viewing = self.screen == Screen::DirectChat
                        && self.active_peer_name() == Some(from.as_str());
                    if !viewing {
                        if let Some(peer) = self.peers.iter_mut().find(|p| p.name == from) {
                            peer.unread += 1;
                        }
                    }
                } else if let Some(name) = self.active_peer_name().map(str::to_string) {
                    self.push_dm(&name, MsgKind::Peer(from), msg);
                } else {
                    self.system_log.push(ChatMessage {
                        kind: MsgKind::Peer(from),
                        text: msg,
                    });
                }
            }
            Event::GroupMessageReceived { group, from, msg } => {
                if let Some(members) = self.group_typing.get_mut(&group) {
                    members.remove(&from);
                }
                if !self.groups.iter().any(|g| g.code == group) {
                    self.groups.push(GroupEntry {
                        name: None,
                        code: group.clone(),
                        unread: 0,
                    });
                }
                self.push_group_msg(&group, MsgKind::Peer(from), msg);
                let viewing = self.screen == Screen::GroupChat
                    && self.active_group_code() == Some(group.as_str());
                if !viewing {
                    if let Some(entry) = self.groups.iter_mut().find(|g| g.code == group) {
                        entry.unread += 1;
                    }
                }
            }
            Event::PeerTyping {
                from,
                group,
                active,
            } => {
                let deadline = Instant::now() + TYPING_TTL;
                match group {
                    None => {
                        if active {
                            self.dm_typing.insert(from, deadline);
                        } else {
                            self.dm_typing.remove(&from);
                        }
                    }
                    Some(code) => {
                        let members = self.group_typing.entry(code).or_default();
                        if active {
                            members.insert(from, deadline);
                        } else {
                            members.remove(&from);
                        }
                    }
                }
            }
            Event::System { text } => {
                self.push_system_active(text);
            }
        }
    }

    fn quit(&mut self) {
        self.should_quit = true;
        let _ = self.cmd_tx.send(UiCommand::Quit);
    }

    fn handle_key(&mut self, key: KeyEvent) {
        if key.kind != KeyEventKind::Press {
            return;
        }

        // Ctrl+C always exits from any screen.
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            self.quit();
            return;
        }

        match self.screen {
            Screen::Username => self.handle_username_key(key),
            Screen::Menu => self.handle_menu_key(key),
            Screen::DirectChat => self.handle_chat_key(key),
            Screen::GroupLobby => self.handle_lobby_key(key),
            Screen::GroupChat => self.handle_group_chat_key(key),
        }
    }

    fn handle_username_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => self.quit(),
            KeyCode::Enter => {
                let candidate = self.username_input.value.trim().to_string();
                match validate_username(&candidate) {
                    Ok(()) => {
                        self.username = candidate.clone();
                        self.username_error = None;
                        self.username_input.clear();
                        self.screen = Screen::Menu;
                        let _ = self.cmd_tx.send(UiCommand::SetUsername {
                            username: candidate,
                        });
                    }
                    Err(msg) => {
                        self.username_error = Some(msg.to_string());
                    }
                }
            }
            _ => {
                if self.username_input.handle_edit_key(key) {
                    self.username_error = None;
                }
            }
        }
    }

    fn handle_menu_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => self.quit(),
            KeyCode::Up | KeyCode::BackTab => {
                self.menu_selected = if self.menu_selected == 0 {
                    MENU_ITEMS - 1
                } else {
                    self.menu_selected - 1
                };
            }
            KeyCode::Down | KeyCode::Tab => {
                self.menu_selected = (self.menu_selected + 1) % MENU_ITEMS;
            }
            KeyCode::Enter => match self.menu_selected {
                0 => {
                    self.screen = Screen::DirectChat;
                    self.scroll_from_bottom = 0;
                    self.clear_active_dm_unread();
                }
                1 => {
                    self.screen = Screen::GroupLobby;
                    self.lobby_mode = LobbyMode::Browse;
                    self.lobby_error = None;
                    self.lobby_selected = 0;
                }
                _ => self.quit(),
            },
            _ => {}
        }
    }

    fn handle_lobby_key(&mut self, key: KeyEvent) {
        match self.lobby_mode {
            LobbyMode::Browse => match key.code {
                KeyCode::Esc => self.screen = Screen::Menu,
                KeyCode::Up | KeyCode::BackTab => {
                    let count = self.lobby_item_count();
                    self.lobby_selected = if self.lobby_selected == 0 {
                        count - 1
                    } else {
                        self.lobby_selected - 1
                    };
                }
                KeyCode::Down | KeyCode::Tab => {
                    let count = self.lobby_item_count();
                    self.lobby_selected = (self.lobby_selected + 1) % count;
                }
                KeyCode::Char('c') => {
                    self.lobby_mode = LobbyMode::Create;
                    self.lobby_input.clear();
                    self.lobby_error = None;
                }
                KeyCode::Char('j') => {
                    self.lobby_mode = LobbyMode::Join;
                    self.lobby_input.clear();
                    self.lobby_error = None;
                }
                KeyCode::Enter => {
                    let n = self.groups.len();
                    if self.lobby_selected < n {
                        self.screen = Screen::GroupChat;
                        self.select_group_index(self.lobby_selected);
                    } else if self.lobby_selected == n {
                        self.lobby_mode = LobbyMode::Create;
                        self.lobby_input.clear();
                        self.lobby_error = None;
                    } else if self.lobby_selected == n + 1 {
                        self.lobby_mode = LobbyMode::Join;
                        self.lobby_input.clear();
                        self.lobby_error = None;
                    } else {
                        self.screen = Screen::Menu;
                    }
                }
                _ => {}
            },
            LobbyMode::Create => match key.code {
                KeyCode::Esc => {
                    self.lobby_mode = LobbyMode::Browse;
                    self.lobby_input.clear();
                    self.lobby_error = None;
                }
                KeyCode::Enter => {
                    let name = self.lobby_input.value.trim().to_string();
                    match validate_group_name(&name) {
                        Ok(()) => {
                            let code = generate_group_code();
                            self.open_or_join_group(code, Some(name));
                        }
                        Err(msg) => {
                            self.lobby_error = Some(msg.to_string());
                        }
                    }
                }
                _ => {
                    if self.lobby_input.handle_edit_key(key) {
                        self.lobby_error = None;
                    }
                }
            },
            LobbyMode::Join => match key.code {
                KeyCode::Esc => {
                    self.lobby_mode = LobbyMode::Browse;
                    self.lobby_input.clear();
                    self.lobby_error = None;
                }
                KeyCode::Enter => {
                    let code = self.lobby_input.value.trim().to_string();
                    match validate_group_code(&code) {
                        Ok(()) => {
                            self.open_or_join_group(code, None);
                        }
                        Err(msg) => {
                            self.lobby_error = Some(msg.to_string());
                        }
                    }
                }
                _ => {
                    if self.lobby_input.handle_edit_key(key) {
                        self.lobby_error = None;
                    }
                }
            },
        }
    }

    fn handle_chat_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => self.screen = Screen::Menu,
            KeyCode::Enter => self.handle_chat_submit(),
            KeyCode::Up | KeyCode::BackTab => self.select_prev_peer(),
            KeyCode::Down | KeyCode::Tab => self.select_next_peer(),
            KeyCode::PageUp => {
                self.scroll_from_bottom = self.scroll_from_bottom.saturating_add(6);
            }
            KeyCode::PageDown => {
                self.scroll_from_bottom = self.scroll_from_bottom.saturating_sub(6);
            }
            _ => {
                if self.chat_input.handle_edit_key(key) {
                    self.maybe_send_dm_typing();
                }
            }
        }
    }

    fn maybe_send_dm_typing(&mut self) {
        if self.chat_input.value.starts_with('/') {
            return;
        }
        let now = Instant::now();
        let ready = self
            .last_typing_sent
            .is_none_or(|t| now.duration_since(t) >= TYPING_THROTTLE);
        if !ready {
            return;
        }
        if let Some(ip) = self.active_peer().map(|p| p.ip) {
            self.last_typing_sent = Some(now);
            let _ = self.cmd_tx.send(UiCommand::Typing {
                to_ip: Some(ip),
                group: None,
                active: true,
            });
        }
    }

    fn maybe_send_group_typing(&mut self) {
        if self.group_input.value.starts_with('/') {
            return;
        }
        let now = Instant::now();
        let ready = self
            .last_typing_sent
            .is_none_or(|t| now.duration_since(t) >= TYPING_THROTTLE);
        if !ready {
            return;
        }
        if let Some(code) = self.active_group_code().map(str::to_string) {
            self.last_typing_sent = Some(now);
            let _ = self.cmd_tx.send(UiCommand::Typing {
                to_ip: None,
                group: Some(code),
                active: true,
            });
        }
    }

    fn active_dm_typing_label(&self) -> Option<String> {
        let name = self.active_peer_name()?;
        let deadline = self.dm_typing.get(name)?;
        if Instant::now() < *deadline {
            Some(format!(" {name} is typing…"))
        } else {
            None
        }
    }

    fn active_group_typing_label(&self) -> Option<String> {
        let code = self.active_group_code()?;
        let members = self.group_typing.get(code)?;
        let now = Instant::now();
        let mut names: Vec<&str> = members
            .iter()
            .filter(|(_, until)| now < **until)
            .map(|(n, _)| n.as_str())
            .collect();
        names.sort_unstable();
        match names.as_slice() {
            [] => None,
            [a] => Some(format!(" {a} is typing…")),
            [a, b] => Some(format!(" {a} and {b} are typing…")),
            [a, b, c] => Some(format!(" {a}, {b}, {c} are typing…")),
            _ => Some(" Many people are typing…".to_string()),
        }
    }

    fn handle_chat_submit(&mut self) {
        let raw = self.chat_input.take_trimmed();
        self.scroll_from_bottom = 0;
        self.last_typing_sent = None;

        if raw.is_empty() {
            return;
        }

        match raw.as_str() {
            "/back" | "/menu" => {
                self.screen = Screen::Menu;
                return;
            }
            "/quit" | "/exit" => {
                self.quit();
                return;
            }
            "/clear" => {
                if let Some(name) = self.active_peer_name().map(str::to_string) {
                    self.conversations.remove(&name);
                } else {
                    self.system_log.clear();
                }
                return;
            }
            "/help" => {
                self.push_system_active(
                    "Commands: /back (or /menu) · /clear · /help · /quit\n\
                     Keys: ↑/↓ or Tab switch peer · PgUp/PgDn scroll · Esc back to menu · Ctrl+C quit",
                );
                return;
            }
            _ => {}
        }

        if let Some(peer) = self.active_peer().cloned() {
            self.push_dm(&peer.name, MsgKind::Me, raw.clone());
            let _ = self.cmd_tx.send(UiCommand::Typing {
                to_ip: Some(peer.ip),
                group: None,
                active: false,
            });
            let _ = self.cmd_tx.send(UiCommand::SendMessage {
                to: peer.name,
                ip: peer.ip,
                text: raw,
            });
        } else {
            self.push_system_active("No peer selected yet — wait for someone to come online.");
        }
    }

    fn handle_group_chat_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => {
                self.screen = Screen::GroupLobby;
                self.lobby_mode = LobbyMode::Browse;
                self.lobby_error = None;
            }
            KeyCode::Enter => self.handle_group_submit(),
            KeyCode::Up | KeyCode::BackTab => self.select_prev_group(),
            KeyCode::Down | KeyCode::Tab => self.select_next_group(),
            KeyCode::PageUp => {
                self.scroll_from_bottom = self.scroll_from_bottom.saturating_add(6);
            }
            KeyCode::PageDown => {
                self.scroll_from_bottom = self.scroll_from_bottom.saturating_sub(6);
            }
            _ => {
                if self.group_input.handle_edit_key(key) {
                    self.maybe_send_group_typing();
                }
            }
        }
    }

    fn handle_group_submit(&mut self) {
        let raw = self.group_input.take_trimmed();
        self.scroll_from_bottom = 0;
        self.last_typing_sent = None;

        if raw.is_empty() {
            return;
        }

        match raw.as_str() {
            "/back" => {
                self.screen = Screen::GroupLobby;
                self.lobby_mode = LobbyMode::Browse;
                return;
            }
            "/menu" => {
                self.screen = Screen::Menu;
                return;
            }
            "/quit" | "/exit" => {
                self.quit();
                return;
            }
            "/clear" => {
                if let Some(code) = self.active_group_code().map(str::to_string) {
                    self.group_conversations.remove(&code);
                }
                return;
            }
            "/leave" => {
                if let Some(code) = self.active_group_code().map(str::to_string) {
                    self.groups.retain(|g| g.code != code);
                    self.group_conversations.remove(&code);
                    let _ = self.cmd_tx.send(UiCommand::LeaveGroup { group: code });
                    if self.groups.is_empty() {
                        self.screen = Screen::GroupLobby;
                        self.lobby_mode = LobbyMode::Browse;
                        self.lobby_selected = 0;
                    } else {
                        self.select_group_index(self.selected_group);
                    }
                }
                return;
            }
            "/help" => {
                self.push_system_active(
                    "Commands: /leave · /back (lobby) · /menu · /clear · /quit\n\
                     Keys: ↑/↓ or Tab switch group · PgUp/PgDn scroll · Esc lobby · Ctrl+C quit",
                );
                return;
            }
            _ => {}
        }

        if let Some(code) = self.active_group_code().map(str::to_string) {
            self.push_group_msg(&code, MsgKind::Me, raw.clone());
            let _ = self.cmd_tx.send(UiCommand::Typing {
                to_ip: None,
                group: Some(code.clone()),
                active: false,
            });
            let _ = self.cmd_tx.send(UiCommand::SendGroupMessage {
                group: code,
                text: raw,
            });
        }
    }
}

fn validate_username(name: &str) -> Result<(), &'static str> {
    if name.is_empty() || name.contains(' ') || name.contains('|') || name.len() > 20 {
        Err("1–20 characters, no spaces, no '|'.")
    } else {
        Ok(())
    }
}

fn validate_group_name(name: &str) -> Result<(), &'static str> {
    if name.is_empty() || name.contains(' ') || name.len() > 24 {
        Err("1–24 characters, no spaces.")
    } else {
        Ok(())
    }
}

fn validate_group_code(code: &str) -> Result<(), &'static str> {
    if code.len() != 4 || !code.bytes().all(|b| b.is_ascii_digit()) {
        Err("Code must be 4 digits (e.g. 4829).")
    } else {
        Ok(())
    }
}

/// Generates a short 4-digit numeric group code (e.g. `4829`) without any extra dependencies.
fn generate_group_code() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let mut seed = nanos ^ (std::process::id() as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let mut code = String::with_capacity(4);
    for _ in 0..4 {
        seed ^= seed >> 12;
        seed ^= seed << 25;
        seed ^= seed >> 27;
        let digit = (seed.wrapping_mul(0x2545_F491_4F6C_DD1D) % 10) as u8;
        code.push((b'0' + digit) as char);
    }
    code
}

/// Entry point called from `main.rs` after `ratatui::init()`.
pub fn run(
    mut terminal: DefaultTerminal,
    initial_username: Option<String>,
    rx: Receiver<Event>,
    cmd_tx: Sender<UiCommand>,
) {
    let mut app = App::new(initial_username, cmd_tx);

    while !app.should_quit {
        let _ = terminal.draw(|frame| draw(frame, &app));

        if event::poll(Duration::from_millis(50)).unwrap_or(false) {
            if let Ok(TermEvent::Key(key)) = event::read() {
                app.handle_key(key);
            }
        }

        // Keep draining network events on every screen so nothing is missed.
        while let Ok(ev) = rx.try_recv() {
            app.apply_event(ev);
        }
    }
}

fn draw(frame: &mut Frame, app: &App) {
    let area = frame.area();
    if area.width < 24 || area.height < 10 {
        let msg =
            Paragraph::new("Terminal too small for TermHinal.").style(Style::default().fg(DIM));
        frame.render_widget(msg, area);
        return;
    }

    match app.screen {
        Screen::Username => draw_username_screen(frame, area, app),
        Screen::Menu => draw_menu_screen(frame, area, app),
        Screen::DirectChat => draw_direct_chat_screen(frame, area, app),
        Screen::GroupLobby => draw_group_lobby_screen(frame, area, app),
        Screen::GroupChat => draw_group_chat_screen(frame, area, app),
    }
}

fn centered_rect(area: Rect, width: u16, height: u16) -> Rect {
    let w = width.min(area.width);
    let h = height.min(area.height);
    let x = area.x + (area.width.saturating_sub(w)) / 2;
    let y = area.y + (area.height.saturating_sub(h)) / 2;
    Rect::new(x, y, w, h)
}

fn logo_lines(inner_width: u16) -> Vec<Line<'static>> {
    if inner_width < 38 {
        return vec![Line::from(Span::styled(
            "termHinal",
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ))];
    }

    let dim_style = Style::default().fg(TEXT).add_modifier(Modifier::BOLD);
    let h_style = Style::default().fg(ACCENT).add_modifier(Modifier::BOLD);

    vec![
        Line::from(vec![
            Span::styled("▀█▀ █▀▀ █▀█ █▄ ▄█ ", dim_style),
            Span::styled("█ █ ▀█▀ ", h_style),
            Span::styled("█▄ █ ▄▀▄ █  ", dim_style),
        ]),
        Line::from(vec![
            Span::styled(" █  █▀  █▀▄ █ █ █ ", dim_style),
            Span::styled("█▀█  █  ", h_style),
            Span::styled("█ ▀█ █▀█ █  ", dim_style),
        ]),
        Line::from(vec![
            Span::styled(" █  █▄▄ █ █ █   █ ", dim_style),
            Span::styled("█ █ ▄█▄ ", h_style),
            Span::styled("█  █ █ █ █▄▄", dim_style),
        ]),
    ]
}

fn draw_username_screen(frame: &mut Frame, area: Rect, app: &App) {
    let [body_area, footer_area] =
        Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).areas(area);

    let card = centered_rect(body_area, 54, 15);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(BORDER))
        .padding(Padding::new(2, 2, 1, 1));
    let inner = block.inner(card);
    frame.render_widget(block, card);

    let logo = logo_lines(inner.width);
    let logo_h = logo.len() as u16;

    let [title_area, _, subtitle_area, _, input_area, hint_area] = Layout::vertical([
        Constraint::Length(logo_h),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(3),
        Constraint::Length(2),
    ])
    .areas(inner);

    frame.render_widget(
        Paragraph::new(logo).alignment(Alignment::Center),
        title_area,
    );

    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            "peer-to-peer LAN chat",
            Style::default().fg(DIM),
        )))
        .alignment(Alignment::Center),
        subtitle_area,
    );

    draw_labeled_input(
        frame,
        input_area,
        " Choose a username ",
        &app.username_input,
        "e.g. afsal",
    );

    let hint_text = if let Some(err) = &app.username_error {
        Line::from(Span::styled(
            err.clone(),
            Style::default().fg(ACCENT).add_modifier(Modifier::ITALIC),
        ))
    } else {
        Line::from(Span::styled(
            "1–20 chars · no spaces · no '|'",
            Style::default().fg(DIM),
        ))
    };
    frame.render_widget(
        Paragraph::new(hint_text).alignment(Alignment::Center),
        hint_area,
    );

    let footer = Line::from(vec![
        Span::styled(" Enter ", Style::default().fg(ACCENT)),
        Span::styled("Continue  ", Style::default().fg(DIM)),
        Span::styled("Esc / Ctrl+C ", Style::default().fg(ACCENT)),
        Span::styled("Quit", Style::default().fg(DIM)),
    ]);
    frame.render_widget(
        Paragraph::new(footer).alignment(Alignment::Center),
        footer_area,
    );
}

fn draw_menu_screen(frame: &mut Frame, area: Rect, app: &App) {
    let [body_area, footer_area] =
        Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).areas(area);

    let card = centered_rect(body_area, 54, 15);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(BORDER))
        .padding(Padding::new(2, 2, 1, 1));
    let inner = block.inner(card);
    frame.render_widget(block, card);

    let logo = logo_lines(inner.width);
    let logo_h = logo.len() as u16;

    let [title_area, _, status_area, _, list_area] = Layout::vertical([
        Constraint::Length(logo_h),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(5),
    ])
    .areas(inner);

    frame.render_widget(
        Paragraph::new(logo).alignment(Alignment::Center),
        title_area,
    );

    let peer_word = if app.peers.len() == 1 {
        "peer"
    } else {
        "peers"
    };
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(format!("@{}", app.username), Style::default().fg(TEXT)),
            Span::styled("  ·  ", Style::default().fg(BORDER)),
            Span::styled(
                format!("● {} {} online", app.peers.len(), peer_word),
                Style::default().fg(if app.peers.is_empty() { DIM } else { ACCENT }),
            ),
        ]))
        .alignment(Alignment::Center),
        status_area,
    );

    let dm_unread = app.total_dm_unread();
    let mut direct_spans = vec![Span::styled(
        "Direct Chat",
        Style::default()
            .fg(if app.menu_selected == 0 { ACCENT } else { TEXT })
            .add_modifier(if app.menu_selected == 0 {
                Modifier::BOLD
            } else {
                Modifier::empty()
            }),
    )];
    if dm_unread > 0 {
        direct_spans.push(Span::styled(
            format!(" ({dm_unread})"),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ));
    }

    let grp_unread = app.total_group_unread();
    let mut group_spans = vec![Span::styled(
        "Group Chat",
        Style::default()
            .fg(if app.menu_selected == 1 { ACCENT } else { TEXT })
            .add_modifier(if app.menu_selected == 1 {
                Modifier::BOLD
            } else {
                Modifier::empty()
            }),
    )];
    if !app.groups.is_empty() {
        group_spans.push(Span::styled(
            format!("  [{} joined]", app.groups.len()),
            Style::default().fg(DIM),
        ));
    }
    if grp_unread > 0 {
        group_spans.push(Span::styled(
            format!(" ({grp_unread})"),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ));
    }

    let quit_spans = vec![Span::styled(
        "Quit",
        Style::default()
            .fg(if app.menu_selected == 2 { ACCENT } else { TEXT })
            .add_modifier(if app.menu_selected == 2 {
                Modifier::BOLD
            } else {
                Modifier::empty()
            }),
    )];

    let menu_items = vec![
        ListItem::new(Line::from(direct_spans)),
        ListItem::new(Line::from(group_spans)),
        ListItem::new(Line::from(quit_spans)),
    ];

    let menu_block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(BORDER))
        .padding(Padding::horizontal(1));

    let list = List::new(menu_items)
        .block(menu_block)
        .highlight_symbol("▸ ")
        .highlight_style(Style::default().fg(ACCENT).add_modifier(Modifier::BOLD));

    let mut state = ListState::default().with_selected(Some(app.menu_selected));
    frame.render_stateful_widget(list, list_area, &mut state);

    let footer = Line::from(vec![
        Span::styled(" ↑/↓ Tab ", Style::default().fg(ACCENT)),
        Span::styled("Select  ", Style::default().fg(DIM)),
        Span::styled("Enter ", Style::default().fg(ACCENT)),
        Span::styled("Open  ", Style::default().fg(DIM)),
        Span::styled("Esc ", Style::default().fg(ACCENT)),
        Span::styled("Quit", Style::default().fg(DIM)),
    ]);
    frame.render_widget(
        Paragraph::new(footer).alignment(Alignment::Center),
        footer_area,
    );
}

fn draw_group_lobby_screen(frame: &mut Frame, area: Rect, app: &App) {
    let [body_area, footer_area] =
        Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).areas(area);

    let extra_rows = app.groups.len().min(6) as u16;
    let card_h = match app.lobby_mode {
        LobbyMode::Browse => (12 + extra_rows).min(body_area.height),
        LobbyMode::Create | LobbyMode::Join => 13.min(body_area.height),
    };

    let card = centered_rect(body_area, 58, card_h);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(BORDER))
        .padding(Padding::new(2, 2, 1, 1));
    let inner = block.inner(card);
    frame.render_widget(block, card);

    match app.lobby_mode {
        LobbyMode::Browse => {
            let [title_area, subtitle_area, _, list_area] = Layout::vertical([
                Constraint::Length(1),
                Constraint::Length(1),
                Constraint::Length(1),
                Constraint::Min(5),
            ])
            .areas(inner);

            frame.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    "Group Chat",
                    Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
                )))
                .alignment(Alignment::Center),
                title_area,
            );

            frame.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    "Create a group or enter a shared code to join",
                    Style::default().fg(DIM),
                )))
                .alignment(Alignment::Center),
                subtitle_area,
            );

            let mut items: Vec<ListItem> = Vec::with_capacity(app.lobby_item_count());
            for (i, group) in app.groups.iter().enumerate() {
                let selected = app.lobby_selected == i;
                let mut spans = vec![
                    Span::styled("# ", Style::default().fg(ACCENT)),
                    Span::styled(
                        group.display_name().to_string(),
                        Style::default()
                            .fg(if selected { ACCENT } else { TEXT })
                            .add_modifier(if selected {
                                Modifier::BOLD
                            } else {
                                Modifier::empty()
                            }),
                    ),
                    Span::styled(format!("  ({})", group.code), Style::default().fg(DIM)),
                ];
                if group.unread > 0 {
                    spans.push(Span::styled(
                        format!("  • {}", group.unread),
                        Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
                    ));
                }
                items.push(ListItem::new(Line::from(spans)));
            }

            let n = app.groups.len();
            items.push(ListItem::new(Line::from(Span::styled(
                "+ Create a new group",
                Style::default()
                    .fg(if app.lobby_selected == n {
                        ACCENT
                    } else {
                        TEXT
                    })
                    .add_modifier(if app.lobby_selected == n {
                        Modifier::BOLD
                    } else {
                        Modifier::empty()
                    }),
            ))));
            items.push(ListItem::new(Line::from(Span::styled(
                "+ Join with group code",
                Style::default()
                    .fg(if app.lobby_selected == n + 1 {
                        ACCENT
                    } else {
                        TEXT
                    })
                    .add_modifier(if app.lobby_selected == n + 1 {
                        Modifier::BOLD
                    } else {
                        Modifier::empty()
                    }),
            ))));
            items.push(ListItem::new(Line::from(Span::styled(
                "← Back to Menu",
                Style::default().fg(if app.lobby_selected == n + 2 {
                    ACCENT
                } else {
                    DIM
                }),
            ))));

            let list_block = Block::default()
                .title(Span::styled(
                    format!(" Your Groups ({}) ", app.groups.len()),
                    Style::default().fg(TEXT),
                ))
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(BORDER))
                .padding(Padding::horizontal(1));

            let list = List::new(items)
                .block(list_block)
                .highlight_symbol("▸ ")
                .highlight_style(Style::default().fg(ACCENT).add_modifier(Modifier::BOLD));

            let mut state = ListState::default().with_selected(Some(app.lobby_selected));
            frame.render_stateful_widget(list, list_area, &mut state);

            let footer = Line::from(vec![
                Span::styled(" ↑/↓ Tab ", Style::default().fg(ACCENT)),
                Span::styled("Select  ", Style::default().fg(DIM)),
                Span::styled("Enter ", Style::default().fg(ACCENT)),
                Span::styled("Open  ", Style::default().fg(DIM)),
                Span::styled("c ", Style::default().fg(ACCENT)),
                Span::styled("Create  ", Style::default().fg(DIM)),
                Span::styled("j ", Style::default().fg(ACCENT)),
                Span::styled("Join  ", Style::default().fg(DIM)),
                Span::styled("Esc ", Style::default().fg(ACCENT)),
                Span::styled("Menu", Style::default().fg(DIM)),
            ]);
            frame.render_widget(
                Paragraph::new(footer).alignment(Alignment::Center),
                footer_area,
            );
        }
        LobbyMode::Create | LobbyMode::Join => {
            let is_create = app.lobby_mode == LobbyMode::Create;
            let [title_area, subtitle_area, _, input_area, hint_area] = Layout::vertical([
                Constraint::Length(1),
                Constraint::Length(1),
                Constraint::Length(1),
                Constraint::Length(3),
                Constraint::Length(2),
            ])
            .areas(inner);

            frame.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    if is_create {
                        "Create Group"
                    } else {
                        "Join Group"
                    },
                    Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
                )))
                .alignment(Alignment::Center),
                title_area,
            );

            frame.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    if is_create {
                        "Name your group — we'll generate a 4-digit join code"
                    } else {
                        "Enter the 4-digit code shared by your friend"
                    },
                    Style::default().fg(DIM),
                )))
                .alignment(Alignment::Center),
                subtitle_area,
            );

            draw_labeled_input(
                frame,
                input_area,
                if is_create {
                    " Group name "
                } else {
                    " Group code "
                },
                &app.lobby_input,
                if is_create {
                    "e.g. rust"
                } else {
                    "e.g. 4829"
                },
            );

            let hint = if let Some(err) = &app.lobby_error {
                Line::from(Span::styled(
                    err.clone(),
                    Style::default().fg(ACCENT).add_modifier(Modifier::ITALIC),
                ))
            } else {
                Line::from(Span::styled(
                    if is_create {
                        "1–24 chars · no spaces"
                    } else {
                        "4 digits (0–9)"
                    },
                    Style::default().fg(DIM),
                ))
            };
            frame.render_widget(Paragraph::new(hint).alignment(Alignment::Center), hint_area);

            let footer = Line::from(vec![
                Span::styled(" Enter ", Style::default().fg(ACCENT)),
                Span::styled(
                    if is_create { "Create  " } else { "Join  " },
                    Style::default().fg(DIM),
                ),
                Span::styled("Esc ", Style::default().fg(ACCENT)),
                Span::styled("Cancel  ", Style::default().fg(DIM)),
                Span::styled("Ctrl+C ", Style::default().fg(ACCENT)),
                Span::styled("Quit", Style::default().fg(DIM)),
            ]);
            frame.render_widget(
                Paragraph::new(footer).alignment(Alignment::Center),
                footer_area,
            );
        }
    }
}

fn draw_direct_chat_screen(frame: &mut Frame, area: Rect, app: &App) {
    let [header_area, body_area, footer_area] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(4),
        Constraint::Length(1),
    ])
    .areas(area);

    draw_header(frame, header_area, "Direct Chat", app);

    let sidebar_w = SIDEBAR_WIDTH.min(body_area.width / 3).max(16);
    let [sidebar_area, main_area] =
        Layout::horizontal([Constraint::Length(sidebar_w), Constraint::Min(10)]).areas(body_area);

    draw_peer_sidebar(frame, sidebar_area, app);

    let [chat_area, typing_area, input_area] = Layout::vertical([
        Constraint::Min(3),
        Constraint::Length(1),
        Constraint::Length(3),
    ])
    .areas(main_area);

    let title = if let Some(peer) = app.active_peer() {
        format!(" {} · {} ", peer.name, peer.ip)
    } else {
        " Chat ".to_string()
    };
    let messages: &[ChatMessage] = if let Some(name) = app.active_peer_name() {
        app.conversations
            .get(name)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    } else {
        app.system_log.as_slice()
    };
    draw_chat_panel(frame, chat_area, &title, messages, app.scroll_from_bottom);
    if let Some(label) = app.active_dm_typing_label() {
        frame.render_widget(
            Paragraph::new(Span::styled(
                label,
                Style::default().fg(DIM).add_modifier(Modifier::ITALIC),
            )),
            typing_area,
        );
    }

    let prompt_label = if let Some(peer) = app.active_peer() {
        format!(" Message {} ", peer.name)
    } else {
        " Message ".to_string()
    };
    let placeholder = if app.peers.is_empty() {
        "Waiting for peers… (or /help)"
    } else {
        "Type a message…"
    };
    draw_labeled_input(frame, input_area, &prompt_label, &app.chat_input, placeholder);
    draw_chat_footer(frame, footer_area, false);
}

fn draw_group_chat_screen(frame: &mut Frame, area: Rect, app: &App) {
    let [header_area, body_area, footer_area] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(4),
        Constraint::Length(1),
    ])
    .areas(area);

    draw_header(frame, header_area, "Group Chat", app);

    let sidebar_w = SIDEBAR_WIDTH.min(body_area.width / 3).max(16);
    let [sidebar_area, main_area] =
        Layout::horizontal([Constraint::Length(sidebar_w), Constraint::Min(10)]).areas(body_area);

    draw_group_sidebar(frame, sidebar_area, app);

    let [chat_area, typing_area, input_area] = Layout::vertical([
        Constraint::Min(3),
        Constraint::Length(1),
        Constraint::Length(3),
    ])
    .areas(main_area);

    let title = if let Some(group) = app.active_group() {
        format!(" # {} · code: {} ", group.display_name(), group.code)
    } else {
        " Group Chat ".to_string()
    };
    let messages: &[ChatMessage] = if let Some(code) = app.active_group_code() {
        app.group_conversations
            .get(code)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    } else {
        &[]
    };
    draw_chat_panel(frame, chat_area, &title, messages, app.scroll_from_bottom);
    if let Some(label) = app.active_group_typing_label() {
        frame.render_widget(
            Paragraph::new(Span::styled(
                label,
                Style::default().fg(DIM).add_modifier(Modifier::ITALIC),
            )),
            typing_area,
        );
    }

    let prompt_label = if let Some(group) = app.active_group() {
        format!(" Message #{} ", group.display_name())
    } else {
        " Message ".to_string()
    };
    draw_labeled_input(
        frame,
        input_area,
        &prompt_label,
        &app.group_input,
        "Type a message… (/leave to exit group)",
    );
    draw_chat_footer(frame, footer_area, true);
}

fn draw_header(frame: &mut Frame, area: Rect, mode: &str, app: &App) {
    let peer_word = if app.peers.len() == 1 {
        "peer"
    } else {
        "peers"
    };

    let line = Line::from(vec![
        Span::styled(
            " termHinal",
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ),
        Span::styled("  │  ", Style::default().fg(BORDER)),
        Span::styled(mode, Style::default().fg(TEXT)),
        Span::styled("  │  ", Style::default().fg(BORDER)),
        Span::styled(format!("@{}", app.username), Style::default().fg(TEXT)),
        Span::styled("  │  ", Style::default().fg(BORDER)),
        Span::styled(
            format!("● {} {} online", app.peers.len(), peer_word),
            Style::default().fg(if app.peers.is_empty() { DIM } else { ACCENT }),
        ),
    ]);

    frame.render_widget(Paragraph::new(line), area);
}

fn draw_peer_sidebar(frame: &mut Frame, area: Rect, app: &App) {
    let block = Block::default()
        .title(Span::styled(
            format!(" Online ({}) ", app.peers.len()),
            Style::default().fg(TEXT).add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(BORDER))
        .padding(Padding::horizontal(1));

    if app.peers.is_empty() {
        let empty = Paragraph::new(Span::styled(
            "No peers yet…",
            Style::default().fg(DIM).add_modifier(Modifier::ITALIC),
        ))
        .block(block);
        frame.render_widget(empty, area);
        return;
    }

    let items: Vec<ListItem> = app
        .peers
        .iter()
        .enumerate()
        .map(|(i, peer)| {
            let is_selected = app.selected_peer == i;
            let mut spans = vec![
                Span::styled("● ", Style::default().fg(ACCENT)),
                Span::styled(
                    peer.name.clone(),
                    Style::default()
                        .fg(if is_selected { ACCENT } else { TEXT })
                        .add_modifier(if is_selected {
                            Modifier::BOLD
                        } else {
                            Modifier::empty()
                        }),
                ),
            ];
            if peer.unread > 0 {
                spans.push(Span::styled(
                    format!(" ({})", peer.unread),
                    Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
                ));
            }
            ListItem::new(Line::from(spans))
        })
        .collect();

    let list = List::new(items)
        .block(block)
        .highlight_symbol("▸ ")
        .highlight_style(Style::default().fg(ACCENT).add_modifier(Modifier::BOLD));

    let mut state = ListState::default().with_selected(Some(app.selected_peer));
    frame.render_stateful_widget(list, area, &mut state);
}

fn draw_group_sidebar(frame: &mut Frame, area: Rect, app: &App) {
    let block = Block::default()
        .title(Span::styled(
            format!(" Groups ({}) ", app.groups.len()),
            Style::default().fg(TEXT).add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(BORDER))
        .padding(Padding::horizontal(1));

    let items: Vec<ListItem> = app
        .groups
        .iter()
        .enumerate()
        .map(|(i, group)| {
            let is_selected = app.selected_group == i;
            let mut spans = vec![
                Span::styled("# ", Style::default().fg(ACCENT)),
                Span::styled(
                    group.display_name().to_string(),
                    Style::default()
                        .fg(if is_selected { ACCENT } else { TEXT })
                        .add_modifier(if is_selected {
                            Modifier::BOLD
                        } else {
                            Modifier::empty()
                        }),
                ),
            ];
            if group.unread > 0 {
                spans.push(Span::styled(
                    format!(" ({})", group.unread),
                    Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
                ));
            }
            ListItem::new(Line::from(spans))
        })
        .collect();

    let list = List::new(items)
        .block(block)
        .highlight_symbol("▸ ")
        .highlight_style(Style::default().fg(ACCENT).add_modifier(Modifier::BOLD));

    let mut state = ListState::default().with_selected(Some(app.selected_group));
    frame.render_stateful_widget(list, area, &mut state);
}

fn draw_chat_panel(
    frame: &mut Frame,
    area: Rect,
    title: &str,
    messages: &[ChatMessage],
    scroll_from_bottom: usize,
) {
    let block = Block::default()
        .title(Span::styled(
            title.to_string(),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(BORDER))
        .padding(Padding::new(1, 1, 0, 0));

    let inner = block.inner(area);
    frame.render_widget(block, area);

    let mut lines: Vec<Line> = Vec::new();
    for msg in messages {
        match &msg.kind {
            MsgKind::Me => {
                lines.push(Line::from(Span::styled(
                    "you",
                    Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
                )));
                for part in msg.text.lines() {
                    lines.push(Line::from(Span::styled(
                        part.to_string(),
                        Style::default().fg(TEXT),
                    )));
                }
            }
            MsgKind::Peer(name) => {
                lines.push(Line::from(Span::styled(
                    name.clone(),
                    Style::default().fg(TEXT).add_modifier(Modifier::BOLD),
                )));
                for part in msg.text.lines() {
                    lines.push(Line::from(Span::styled(
                        part.to_string(),
                        Style::default().fg(TEXT),
                    )));
                }
            }
            MsgKind::System => {
                for part in msg.text.lines() {
                    lines.push(Line::from(Span::styled(
                        part.to_string(),
                        Style::default().fg(DIM).add_modifier(Modifier::ITALIC),
                    )));
                }
            }
        }
        lines.push(Line::from(""));
    }

    if lines.is_empty() {
        lines.push(Line::from(Span::styled(
            "No messages yet. Say hello!",
            Style::default().fg(DIM).add_modifier(Modifier::ITALIC),
        )));
    }

    let wrap_width = inner.width.max(1) as usize;
    let total_visual_lines = wrapped_line_count(&lines, wrap_width);
    let view_height = inner.height as usize;
    let max_scroll = total_visual_lines.saturating_sub(view_height);
    let clamped_from_bottom = scroll_from_bottom.min(max_scroll);
    let scroll_y = max_scroll.saturating_sub(clamped_from_bottom);

    let paragraph = Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .scroll((scroll_y.min(u16::MAX as usize) as u16, 0));

    frame.render_widget(paragraph, inner);

    if total_visual_lines > view_height {
        let mut scrollbar_state = ScrollbarState::new(max_scroll).position(scroll_y);
        let scrollbar = Scrollbar::new(ScrollbarOrientation::VerticalRight)
            .style(Style::default().fg(BORDER))
            .thumb_style(Style::default().fg(DIM));
        frame.render_stateful_widget(
            scrollbar,
            area.inner(Margin {
                vertical: 1,
                horizontal: 0,
            }),
            &mut scrollbar_state,
        );
    }
}

fn draw_labeled_input(
    frame: &mut Frame,
    area: Rect,
    title: &str,
    input: &TextInput,
    placeholder: &str,
) {
    let block = Block::default()
        .title(Span::styled(title.to_string(), Style::default().fg(DIM)))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(ACCENT));

    let inner = block.inner(area);
    frame.render_widget(block, area);

    let prefix = "› ";
    let prefix_len = 2u16;
    let max_text_width = inner.width.saturating_sub(prefix_len) as usize;
    let (visible, cursor_offset) = input.visible_slice(max_text_width);

    let line = if input.value.is_empty() {
        Line::from(vec![
            Span::styled(prefix, Style::default().fg(ACCENT)),
            Span::styled(placeholder.to_string(), Style::default().fg(DIM)),
        ])
    } else {
        Line::from(vec![
            Span::styled(prefix, Style::default().fg(ACCENT)),
            Span::styled(visible, Style::default().fg(TEXT)),
        ])
    };

    frame.render_widget(Paragraph::new(line), inner);

    if inner.width > prefix_len && inner.height > 0 {
        let cursor_x =
            (inner.x + prefix_len + cursor_offset as u16).min(inner.x + inner.width - 1);
        frame.set_cursor_position(Position::new(cursor_x, inner.y));
    }
}

fn draw_chat_footer(frame: &mut Frame, area: Rect, is_group: bool) {
    let hints = Line::from(vec![
        Span::styled(" ↑/↓ Tab ", Style::default().fg(ACCENT)),
        Span::styled(if is_group { "Group  " } else { "Peer  " }, Style::default().fg(DIM)),
        Span::styled("Enter ", Style::default().fg(ACCENT)),
        Span::styled("Send  ", Style::default().fg(DIM)),
        Span::styled("PgUp/PgDn ", Style::default().fg(ACCENT)),
        Span::styled("Scroll  ", Style::default().fg(DIM)),
        Span::styled("/help ", Style::default().fg(ACCENT)),
        Span::styled("Help  ", Style::default().fg(DIM)),
        Span::styled("Esc ", Style::default().fg(ACCENT)),
        Span::styled(if is_group { "Lobby  " } else { "Menu  " }, Style::default().fg(DIM)),
        Span::styled("Ctrl+C ", Style::default().fg(ACCENT)),
        Span::styled("Quit", Style::default().fg(DIM)),
    ]);

    frame.render_widget(Paragraph::new(hints), area);
}

fn wrapped_line_count(lines: &[Line<'_>], width: usize) -> usize {
    if width == 0 {
        return lines.len();
    }
    lines
        .iter()
        .map(|line| {
            let w = line.width();
            if w == 0 { 1 } else { w.div_ceil(width) }
        })
        .sum()
}
