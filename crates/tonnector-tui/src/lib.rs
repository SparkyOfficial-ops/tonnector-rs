//! Interactive terminal UI (`tonnector --tui`) powered by `ratatui` + `crossterm`.

pub mod app;

use std::io;
use std::time::Duration;

use crossterm::event::{self, Event, KeyCode, KeyEventKind};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::layout::{Constraint, Direction, Layout};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph};
use ratatui::{Frame, Terminal};
use tonnector_bridge::BridgeHub;
use tonnector_core::WalletEngine;

pub use app::{ActiveTab, TuiApp};

/// Launch the interactive TUI loop until the user presses `q` or `Ctrl+C`.
pub fn run_tui(base_url: String, engine: WalletEngine, bridge: BridgeHub) -> anyhow::Result<()> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let mut app = TuiApp::new(base_url, engine, bridge);
    let res = run_event_loop(&mut terminal, &mut app);

    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;
    res
}

fn run_event_loop(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    app: &mut TuiApp,
) -> anyhow::Result<()> {
    while !app.should_quit {
        terminal.draw(|frame| draw_ui(frame, app))?;

        if event::poll(Duration::from_millis(120))? {
            if let Event::Key(key) = event::read()? {
                if key.kind != KeyEventKind::Press {
                    continue;
                }
                match key.code {
                    KeyCode::Char('q') | KeyCode::Esc => app.should_quit = true,
                    KeyCode::Down | KeyCode::Char('j') => app.next_item(),
                    KeyCode::Up | KeyCode::Char('k') => app.prev_item(),
                    KeyCode::Tab => app.toggle_tab(),
                    KeyCode::Char('a') | KeyCode::Enter => app.approve_selected(),
                    KeyCode::Char('r') => app.reject_selected(),
                    KeyCode::Char('n') => app.toggle_network(),
                    KeyCode::Char('v') => app.toggle_version(),
                    KeyCode::Char('p') => app.cycle_policy(),
                    _ => {}
                }
            }
        }
    }
    Ok(())
}

fn draw_ui(frame: &mut Frame, app: &TuiApp) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(4),
            Constraint::Min(10),
            Constraint::Length(3),
        ])
        .split(frame.area());

    let wallet_line = if let Some(w) = app.wallet() {
        format!(
            " {} ({}) | {} | seqno={} | {} ",
            w.address_non_bounceable, w.version, w.network, w.seqno, app.base_url
        )
    } else {
        format!(" tonnector-rs | {} ", app.base_url)
    };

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
            " Bridge: {}/bridge | Sessions: {} | Policy: connect={:?}, tx={:?}",
            app.base_url,
            app.engine.list_sessions().iter().filter(|s| s.active).count(),
            app.engine.policy().connect,
            app.engine.policy().tx
        )),
    ])
    .block(Block::default().borders(Borders::ALL).title("Wallet & Bridge"));
    frame.render_widget(header, chunks[0]);

    let body = Paragraph::new("Loading panels...")
        .block(Block::default().borders(Borders::ALL).title("Inspector"));
    frame.render_widget(body, chunks[1]);

    let footer = Paragraph::new(app.status_message.as_str())
        .style(Style::default().fg(Color::Yellow))
        .block(Block::default().borders(Borders::ALL).title("Controls"));
    frame.render_widget(footer, chunks[2]);
}
