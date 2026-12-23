//! Complete 3-screen `ratatui` terminal UI for TermHinal:
//!   1. `Username`   — centered username prompt (skipped if valid CLI arg passed)
//!   2. `Menu`       — centered main menu (Direct Chat, Group Chat coming soon, Quit)
//!   3. `DirectChat` — peer sidebar + chat log + message input
//!
//! You do NOT need to edit this file to wire up networking.
//! It communicates with `main.rs` through two simple channels:
//!   - IN:  `rx: Receiver<Event>`       (from `src/events.rs`)
//!   - OUT: `cmd_tx: Sender<UiCommand>` (defined below)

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
use std::time::Duration;

const SIDEBAR_WIDTH: u16 = 24;
const MENU_ITEMS: usize = 3; // Direct Chat, Group Chat, Quit

/// Commands sent FROM the UI TO your logic in `main.rs`.
pub enum UiCommand {
    /// Sent once when a valid username is chosen (or immediately if passed via CLI arg).
    SetUsername { username: String },
    /// User pressed Enter with a peer selected in Direct Chat.
    SendMessage { to: String, ip: IpAddr, text: String },
    /// User exited (`Esc` on Menu, `Ctrl+C`, or `/quit`).
    Quit,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Screen {
    Username,
    Menu,
    DirectChat,
}

#[derive(Clone)]
struct PeerEntry {
    name: String,
    ip: IpAddr,
    unread: usize,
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
        self.value.clear();
        self.cursor = 0;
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
    menu_notice: Option<String>,
    peers: Vec<PeerEntry>,
    /// Chat histories keyed by peer username.
    conversations: HashMap<String, Vec<ChatMessage>>,
    /// Notices shown when no peer is selected yet.
    system_log: Vec<ChatMessage>,
    /// Selected index into `peers`.
    selected_peer: usize,
    chat_input: TextInput,
    /// Lines scrolled UP from the bottom of the active chat (0 = follow latest).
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
            menu_notice: None,
            peers: Vec::new(),
            conversations: HashMap::new(),
            system_log: vec![ChatMessage {
                kind: MsgKind::System,
                text: "Waiting for peers on your local network… Type /help for commands."
                    .to_string(),
            }],
            selected_peer: 0,
            chat_input: TextInput::new(),
            scroll_from_bottom: 0,
            should_quit: false,
            cmd_tx,
        }
    }

    fn total_unread(&self) -> usize {
        self.peers.iter().map(|p| p.unread).sum()
    }

    fn active_peer(&self) -> Option<&PeerEntry> {
        self.peers.get(self.selected_peer)
    }

    fn active_peer_name(&self) -> Option<&str> {
        self.active_peer().map(|p| p.name.as_str())
    }

    fn push_message(&mut self, peer_name: &str, kind: MsgKind, text: String) {
        self.conversations
            .entry(peer_name.to_string())
            .or_default()
            .push(ChatMessage { kind, text });
    }

    fn push_system_active(&mut self, text: impl Into<String>) {
        let text = text.into();
        if let Some(name) = self.active_peer_name().map(str::to_string) {
            self.push_message(&name, MsgKind::System, text);
        } else {
            self.system_log.push(ChatMessage {
                kind: MsgKind::System,
                text,
            });
        }
    }

    fn clear_active_unread(&mut self) {
        if self.screen == Screen::DirectChat {
            if let Some(peer) = self.peers.get_mut(self.selected_peer) {
                peer.unread = 0;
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
        self.clear_active_unread();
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
                    self.push_message(&name, MsgKind::System, format!("{name} ({ip}) is online."));
                    if was_empty {
                        self.select_peer_index(0);
                    }
                }
            }
            Event::PeerOffline { name } => {
                self.peers.retain(|p| p.name != name);
                self.push_message(&name, MsgKind::System, format!("{name} went offline."));
                self.select_peer_index(self.selected_peer);
            }
            Event::MessageReceived { from, msg } => {
                let is_known = self.peers.iter().any(|p| p.name == from);
                if is_known {
                    self.push_message(&from, MsgKind::Peer(from.clone()), msg);
                    let viewing_this_peer = self.screen == Screen::DirectChat
                        && self.active_peer_name() == Some(from.as_str());
                    if !viewing_this_peer {
                        if let Some(peer) = self.peers.iter_mut().find(|p| p.name == from) {
                            peer.unread += 1;
                        }
                    }
                } else if let Some(name) = self.active_peer_name().map(str::to_string) {
                    self.push_message(&name, MsgKind::Peer(from), msg);
                } else {
                    self.system_log.push(ChatMessage {
                        kind: MsgKind::Peer(from),
                        text: msg,
                    });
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
                        self.username_input.take_trimmed();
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
                self.menu_notice = None;
            }
            KeyCode::Down | KeyCode::Tab => {
                self.menu_selected = (self.menu_selected + 1) % MENU_ITEMS;
                self.menu_notice = None;
            }
            KeyCode::Enter => match self.menu_selected {
                0 => {
                    self.menu_notice = None;
                    self.screen = Screen::DirectChat;
                    self.scroll_from_bottom = 0;
                    self.clear_active_unread();
                }
                1 => {
                    self.menu_notice =
                        Some("Group Chat is coming in the next version.".to_string());
                }
                _ => self.quit(),
            },
            _ => {}
        }
    }

    fn handle_chat_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => {
                self.screen = Screen::Menu;
                self.menu_notice = None;
            }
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
                self.chat_input.handle_edit_key(key);
            }
        }
    }

    fn handle_chat_submit(&mut self) {
        let raw = self.chat_input.take_trimmed();
        self.scroll_from_bottom = 0;

        if raw.is_empty() {
            return;
        }

        match raw.as_str() {
            "/back" | "/menu" => {
                self.screen = Screen::Menu;
                self.menu_notice = None;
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
            self.push_message(&peer.name, MsgKind::Me, raw.clone());
            let _ = self.cmd_tx.send(UiCommand::SendMessage {
                to: peer.name,
                ip: peer.ip,
                text: raw,
            });
        } else {
            self.push_system_active("No peer selected yet — wait for someone to come online.");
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

        // Keep draining network events on every screen so nothing is missed on Menu.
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
            Span::styled("█ █ ", h_style),
            Span::styled("▀█▀ █▄ █ ▄▀▄ █  ", dim_style),
        ]),
        Line::from(vec![
            Span::styled(" █  █▀  █▀▄ █ █ █ ", dim_style),
            Span::styled("█▀█ ", h_style),
            Span::styled(" █  █ ▀█ █▀█ █  ", dim_style),
        ]),
        Line::from(vec![
            Span::styled(" █  █▄▄ █ █ █   █ ", dim_style),
            Span::styled("█ █ ", h_style),
            Span::styled("▄█▄ █  █ █ █ █▄▄", dim_style),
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

    let input_block = Block::default()
        .title(Span::styled(
            " Choose a username ",
            Style::default().fg(ACCENT),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(ACCENT));
    let input_inner = input_block.inner(input_area);
    frame.render_widget(input_block, input_area);

    let prefix = "› ";
    let prefix_len = 2u16;
    let max_text_width = input_inner.width.saturating_sub(prefix_len) as usize;
    let (visible, cursor_offset) = app.username_input.visible_slice(max_text_width);

    let input_line = if app.username_input.value.is_empty() {
        Line::from(vec![
            Span::styled(prefix, Style::default().fg(ACCENT)),
            Span::styled("e.g. alice", Style::default().fg(DIM)),
        ])
    } else {
        Line::from(vec![
            Span::styled(prefix, Style::default().fg(ACCENT)),
            Span::styled(visible, Style::default().fg(TEXT)),
        ])
    };
    frame.render_widget(Paragraph::new(input_line), input_inner);

    if input_inner.width > prefix_len && input_inner.height > 0 {
        let cx =
            (input_inner.x + prefix_len + cursor_offset as u16).min(input_inner.x + input_inner.width - 1);
        frame.set_cursor_position(Position::new(cx, input_inner.y));
    }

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
    frame.render_widget(Paragraph::new(footer).alignment(Alignment::Center), footer_area);
}

fn draw_menu_screen(frame: &mut Frame, area: Rect, app: &App) {
    let [body_area, footer_area] =
        Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).areas(area);

    let card = centered_rect(body_area, 54, 16);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(BORDER))
        .padding(Padding::new(2, 2, 1, 1));
    let inner = block.inner(card);
    frame.render_widget(block, card);

    let logo = logo_lines(inner.width);
    let logo_h = logo.len() as u16;

    let [title_area, _, status_area, _, list_area, notice_area] = Layout::vertical([
        Constraint::Length(logo_h),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(5),
        Constraint::Length(1),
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

    let unread = app.total_unread();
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
    if unread > 0 {
        direct_spans.push(Span::styled(
            format!(" ({unread})"),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ));
    }

    let group_spans = vec![
        Span::styled(
            "Group Chat",
            Style::default().fg(if app.menu_selected == 1 { ACCENT } else { DIM }),
        ),
        Span::styled("  (coming soon)", Style::default().fg(DIM)),
    ];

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

    if let Some(notice) = &app.menu_notice {
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                notice.clone(),
                Style::default().fg(DIM).add_modifier(Modifier::ITALIC),
            )))
            .alignment(Alignment::Center),
            notice_area,
        );
    }

    let footer = Line::from(vec![
        Span::styled(" ↑/↓ Tab ", Style::default().fg(ACCENT)),
        Span::styled("Select  ", Style::default().fg(DIM)),
        Span::styled("Enter ", Style::default().fg(ACCENT)),
        Span::styled("Open  ", Style::default().fg(DIM)),
        Span::styled("Esc ", Style::default().fg(ACCENT)),
        Span::styled("Quit", Style::default().fg(DIM)),
    ]);
    frame.render_widget(Paragraph::new(footer).alignment(Alignment::Center), footer_area);
}

fn draw_direct_chat_screen(frame: &mut Frame, area: Rect, app: &App) {
    let [header_area, body_area, footer_area] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(4),
        Constraint::Length(1),
    ])
    .areas(area);

    draw_header(frame, header_area, app);

    let sidebar_w = SIDEBAR_WIDTH.min(body_area.width / 3).max(16);
    let [sidebar_area, main_area] =
        Layout::horizontal([Constraint::Length(sidebar_w), Constraint::Min(10)]).areas(body_area);

    draw_sidebar(frame, sidebar_area, app);

    let [chat_area, input_area] =
        Layout::vertical([Constraint::Min(3), Constraint::Length(3)]).areas(main_area);

    draw_chat(frame, chat_area, app);
    draw_input(frame, input_area, app);
    draw_chat_footer(frame, footer_area);
}

fn draw_header(frame: &mut Frame, area: Rect, app: &App) {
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
        Span::styled("Direct Chat", Style::default().fg(TEXT)),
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

fn draw_sidebar(frame: &mut Frame, area: Rect, app: &App) {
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

fn draw_chat(frame: &mut Frame, area: Rect, app: &App) {
    let title = if let Some(peer) = app.active_peer() {
        format!(" {} · {} ", peer.name, peer.ip)
    } else {
        " Chat ".to_string()
    };

    let block = Block::default()
        .title(Span::styled(
            title,
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(BORDER))
        .padding(Padding::new(1, 1, 0, 0));

    let inner = block.inner(area);
    frame.render_widget(block, area);

    let messages: &[ChatMessage] = if let Some(name) = app.active_peer_name() {
        app.conversations
            .get(name)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    } else {
        app.system_log.as_slice()
    };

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
    let clamped_from_bottom = app.scroll_from_bottom.min(max_scroll);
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

fn draw_input(frame: &mut Frame, area: Rect, app: &App) {
    let prompt_label = if let Some(peer) = app.active_peer() {
        format!(" Message {} ", peer.name)
    } else {
        " Message ".to_string()
    };

    let block = Block::default()
        .title(Span::styled(prompt_label, Style::default().fg(DIM)))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(ACCENT));

    let inner = block.inner(area);
    frame.render_widget(block, area);

    let prefix = "› ";
    let prefix_len = 2u16;
    let max_text_width = inner.width.saturating_sub(prefix_len) as usize;
    let (visible, cursor_offset) = app.chat_input.visible_slice(max_text_width);

    let placeholder = if app.peers.is_empty() {
        "Waiting for peers… (or /help)"
    } else {
        "Type a message…"
    };

    let line = if app.chat_input.value.is_empty() {
        Line::from(vec![
            Span::styled(prefix, Style::default().fg(ACCENT)),
            Span::styled(placeholder, Style::default().fg(DIM)),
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

fn draw_chat_footer(frame: &mut Frame, area: Rect) {
    let hints = Line::from(vec![
        Span::styled(" ↑/↓ Tab ", Style::default().fg(ACCENT)),
        Span::styled("Peer  ", Style::default().fg(DIM)),
        Span::styled("Enter ", Style::default().fg(ACCENT)),
        Span::styled("Send  ", Style::default().fg(DIM)),
        Span::styled("PgUp/PgDn ", Style::default().fg(ACCENT)),
        Span::styled("Scroll  ", Style::default().fg(DIM)),
        Span::styled("/help ", Style::default().fg(ACCENT)),
        Span::styled("Help  ", Style::default().fg(DIM)),
        Span::styled("Esc ", Style::default().fg(ACCENT)),
        Span::styled("Menu  ", Style::default().fg(DIM)),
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
