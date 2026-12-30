use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListItem, Paragraph, Wrap};
use ratatui::Frame;
use tonnector_core::{RequestStatus, WalletRequest};
use tonnector_ton::DecodedPayload;

use crate::{ActiveTab, TuiApp};

pub fn draw(frame: &mut Frame, app: &TuiApp) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(4),
            Constraint::Min(10),
            Constraint::Length(3),
        ])
        .split(frame.area());

    render_header(frame, app, chunks[0]);
    match app.active_tab {
        ActiveTab::Requests => render_requests_view(frame, app, chunks[1]),
        ActiveTab::Frames => render_frames_view(frame, app, chunks[1]),
    }
    render_footer(frame, app, chunks[2]);
}

fn render_header(frame: &mut Frame, app: &TuiApp, area: Rect) {
    let wallet_line = if let Some(w) = app.wallet() {
        format!(
            " {} ({}) | {} | seqno={} | {} ",
            w.address_non_bounceable, w.version, w.network, w.seqno, app.base_url
        )
    } else {
        format!(" tonnector-rs | {} ", app.base_url)
    };

    let policy = app.engine.policy();
    let chaos = app.engine.chaos();
    let sessions = app
        .engine
        .list_sessions()
        .into_iter()
        .filter(|s| s.active)
        .count();

    let header = Paragraph::new(vec![
        Line::from(vec![
            Span::styled(
                " tonnector-rs TUI ",
                Style::default()
                    .fg(Color::Black)
                    .bg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw(wallet_line),
        ]),
        Line::from(format!(
            " Bridge: {}/bridge | Sessions: {} | Policy: connect={:?}, tx={:?} | Chaos: {}",
            app.base_url,
            sessions,
            policy.connect,
            policy.tx,
            if chaos.is_active() { "ACTIVE" } else { "OFF" }
        )),
    ])
    .block(
        Block::default()
            .borders(Borders::ALL)
            .title("Wallet & Bridge"),
    );
    frame.render_widget(header, area);
}

fn render_requests_view(frame: &mut Frame, app: &TuiApp, area: Rect) {
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(42), Constraint::Percentage(58)])
        .split(area);

    let reqs = app.requests();
    let items: Vec<ListItem> = if reqs.is_empty() {
        vec![ListItem::new(
            "  Waiting for TonConnect requests (/tc or /bridge)...",
        )]
    } else {
        reqs.iter()
            .enumerate()
            .map(|(idx, r)| {
                let (tag, color) = match r.status {
                    RequestStatus::Pending => ("[PENDING] ", Color::Yellow),
                    RequestStatus::Approved => ("[APPROVED]", Color::Green),
                    RequestStatus::Rejected => ("[REJECTED]", Color::Red),
                    RequestStatus::Failed => ("[FAILED]  ", Color::Red),
                };
                let prefix = if idx == app.selected_request {
                    "▶ "
                } else {
                    "  "
                };
                let style = if idx == app.selected_request {
                    Style::default()
                        .fg(color)
                        .add_modifier(Modifier::BOLD | Modifier::REVERSED)
                } else {
                    Style::default().fg(color)
                };
                ListItem::new(Line::from(vec![
                    Span::raw(prefix),
                    Span::styled(tag, style),
                    Span::raw(format!(" {}", r.summary)),
                ]))
            })
            .collect()
    };

    let list = List::new(items).block(
        Block::default()
            .borders(Borders::ALL)
            .title("Requests (j/k select, a approve, r reject)"),
    );
    frame.render_widget(list, cols[0]);

    let detail_lines = if let Some(req) = reqs.get(app.selected_request) {
        format_request_detail(req)
    } else {
        vec![Line::from("No request selected.")]
    };

    let detail = Paragraph::new(detail_lines)
        .wrap(Wrap { trim: false })
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title("Transaction & Payload Inspector"),
        );
    frame.render_widget(detail, cols[1]);
}

fn format_request_detail(req: &WalletRequest) -> Vec<Line<'static>> {
    let mut lines = vec![
        Line::from(format!("ID:      {}", req.id)),
        Line::from(format!("Kind:    {:?} ({:?})", req.kind, req.status)),
        Line::from(format!("dApp ID: {}", req.dapp_client_id)),
        Line::from(""),
    ];

    if let Some(c) = &req.connect {
        lines.push(Line::from(format!("Manifest: {}", c.manifest_url)));
        lines.push(Line::from(format!("Domain:   {}", c.domain)));
        lines.push(Line::from(format!(
            "ton_proof: {}",
            c.ton_proof_payload.as_deref().unwrap_or("none")
        )));
    }

    if let Some(tx) = &req.transaction {
        lines.push(Line::from(format!(
            "Total: {} TON ({} messages)",
            tx.total_amount_ton,
            tx.messages.len()
        )));
        if let Some(warn) = &tx.valid_until_warning {
            lines.push(Line::from(Span::styled(
                format!("WARNING: {warn}"),
                Style::default().fg(Color::Yellow),
            )));
        }
        lines.push(Line::from(""));
        for (i, m) in tx.messages.iter().enumerate() {
            lines.push(Line::from(Span::styled(
                format!("--- Message #{} ({} TON) ---", i + 1, m.amount_ton),
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            )));
            lines.push(Line::from(format!(
                "  To:      {}",
                m.address_non_bounceable
            )));
            lines.push(Line::from(format!("  Raw:     {}", m.address_raw)));
            lines.push(Line::from(format!(
                "  Decoded: {}",
                summarize_decoded(&m.decoded)
            )));
        }
    }

    if let Some(sd) = &req.sign_data {
        lines.push(Line::from(format!("SignData ({}):", sd.variant)));
        lines.push(Line::from(format!("  {}", sd.preview)));
    }

    lines
}

fn summarize_decoded(d: &DecodedPayload) -> String {
    match d {
        DecodedPayload::Empty => "empty".into(),
        DecodedPayload::TextComment { text } => format!("TextComment(\"{text}\")"),
        DecodedPayload::JettonTransfer {
            amount,
            destination,
            ..
        } => format!(
            "JettonTransfer(amount={amount}, to={})",
            destination
                .as_ref()
                .map(|a| a.non_bounceable.as_str())
                .unwrap_or("?")
        ),
        DecodedPayload::JettonBurn { amount, .. } => format!("JettonBurn(amount={amount})"),
        DecodedPayload::NftTransfer { new_owner, .. } => format!(
            "NftTransfer(newOwner={})",
            new_owner
                .as_ref()
                .map(|a| a.non_bounceable.as_str())
                .unwrap_or("?")
        ),
        DecodedPayload::StonfiSwap {
            version, min_out, ..
        } => format!(
            "STON.fi Swap {version} (minOut={})",
            min_out.as_deref().unwrap_or("?")
        ),
        DecodedPayload::DedustSwap {
            variant,
            amount,
            limit,
            ..
        } => format!(
            "DeDust Swap {variant} (amount={}, limit={})",
            amount.as_deref().unwrap_or("?"),
            limit.as_deref().unwrap_or("?")
        ),
        DecodedPayload::Unknown {
            opcode,
            bits,
            refs_count,
            ..
        } => format!(
            "Unknown(op={}, {} bits, {} refs)",
            opcode.as_deref().unwrap_or("none"),
            bits,
            refs_count
        ),
        DecodedPayload::InvalidBoc { error } => format!("InvalidBoC({error})"),
    }
}

fn render_frames_view(frame: &mut Frame, app: &TuiApp, area: Rect) {
    let frames = app.frames();
    let items: Vec<ListItem> = if frames.is_empty() {
        vec![ListItem::new("  No SSE bridge frames captured yet.")]
    } else {
        frames
            .into_iter()
            .map(|f| {
                let from_short: String = f.from.chars().take(10).collect();
                let to_short: String = f.to.chars().take(10).collect();
                ListItem::new(format!(
                    "  #{:<4} {:<14} {from_short}… -> {to_short}… ({}B, ttl {}s)",
                    f.event_id,
                    f.topic.unwrap_or_else(|| "msg".into()),
                    f.bytes_len,
                    f.ttl_secs,
                ))
            })
            .collect()
    };

    let list = List::new(items).block(
        Block::default()
            .borders(Borders::ALL)
            .title("Raw SSE Bridge Frames (Tab to switch back to Requests)"),
    );
    frame.render_widget(list, area);
}

fn render_footer(frame: &mut Frame, app: &TuiApp, area: Rect) {
    let footer = Paragraph::new(app.status_message.as_str())
        .style(Style::default().fg(Color::Yellow))
        .block(Block::default().borders(Borders::ALL).title("Controls"));
    frame.render_widget(footer, area);
}
