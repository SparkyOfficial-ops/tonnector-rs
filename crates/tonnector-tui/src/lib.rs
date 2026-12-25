//! Interactive terminal UI (`tonnector --tui`) powered by `ratatui` + `crossterm`.

pub mod app;
pub mod ui;

use std::io;
use std::time::Duration;

use crossterm::event::{self, Event, KeyCode, KeyEventKind};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;
use tonnector_bridge::BridgeHub;
use tonnector_core::WalletEngine;

pub use app::{ActiveTab, TuiApp};

/// Launch the interactive TUI loop until the user presses `q` or `Esc`.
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
        terminal.draw(|frame| ui::draw(frame, app))?;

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
