//! Input wakes the UI immediately. Publication and animation use a separate
//! clock and missed ticks are skipped. The backend writes only changed cells.
use super::*;
use crossterm::{
    cursor::Show,
    event::{
        DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
        Event, EventStream,
    },
    execute,
    style::ResetColor,
    terminal::{self, EnterAlternateScreen, LeaveAlternateScreen},
};
use futures_util::StreamExt;
use ratatui::{Terminal, backend::CrosstermBackend};
use std::{io::Write, time::Duration};
use tokio::time::{self, MissedTickBehavior};

struct Restore;
impl Drop for Restore {
    fn drop(&mut self) {
        let _ = execute!(
            io::stdout(),
            DisableBracketedPaste,
            DisableMouseCapture,
            ResetColor,
            Show,
            LeaveAlternateScreen
        );
        let _ = terminal::disable_raw_mode();
    }
}

pub(super) fn run(
    feed: &Feed,
    index: &mut halo_core::Reader,
    mut screen: Screen,
) -> io::Result<()> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()?;
    terminal::enable_raw_mode()?;
    let _restore = Restore;
    let mut out = io::BufWriter::new(io::stdout());
    execute!(
        out,
        EnterAlternateScreen,
        EnableMouseCapture,
        EnableBracketedPaste
    )?;
    out.flush()?;
    let mut term = Terminal::new(CrosstermBackend::new(out))?;
    term.clear()?;
    let mut events = EventStream::new();
    let mut previous = None;
    let mut dirty = true;
    let mut refresh = true;
    runtime.block_on(async {
        let mut clock = time::interval(Duration::from_millis(33));
        clock.set_missed_tick_behavior(MissedTickBehavior::Skip);
        while !feed.done.load(Ordering::Acquire) && !feed.stopping() {
            // Bound each turn under a burst. Drain more publications between
            // paints, yielding to the keyboard after every batch.
            let (state, pending) = Status::read(feed, index);
            let p = index.pool();
            if refresh && screen.advance_playback(p, std::time::Instant::now()) {
                dirty = true;
            }
            if dirty
                || (refresh
                    && (previous.as_ref() != Some(&state)
                        || screen.motion.active()
                        || (screen.goto.is_some() && !pending && state.state != "scanning")))
            {
                screen.motion.tick(
                    &state,
                    screen.held.is_none() && screen.page.query.at.is_none(),
                );
                term.draw(|frame| {
                    screen.sync(p);
                    screen.land(p, !pending && state.state != "scanning");
                    if !screen.page.stream && screen.held.is_none() {
                        if let (Some(id), Some(slot)) = (screen.pending_entry(p), &feed.priority) {
                            slot.store(id.number(), Ordering::Relaxed);
                        }
                    }
                    screen.paint(frame.buffer_mut(), p, &state);
                })?;
                previous = Some(state);
                dirty = false;
            }
            refresh = false;
            tokio::select! {
                next=events.next()=>{
                    let Some(event)=next.transpose()? else{break};
                    dirty=true;
                    match event {
                        Event::Paste(text)=>screen.paste(p,&text),
                        Event::Key(key)=>{
                            if !screen.input(p,key) {break}
                        }
                        Event::Mouse(mouse)=>{
                            let old=screen.hover;
                            if !screen.mouse(p,mouse) {break}
                            if matches!(mouse.kind,crossterm::event::MouseEventKind::Moved) {
                                dirty=old!=screen.hover;
                            }
                        }
                        Event::Resize(..)=>term.clear()?,
                        _=>dirty=false,
                    }
                }
                _=clock.tick()=>refresh=true,
                _=tokio::task::yield_now(),if pending=>{}
            }
        }
        Ok(())
    })
}
