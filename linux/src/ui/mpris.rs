//! MPRIS (org.mpris.MediaPlayer2) so media keys and the GNOME/KDE media widgets work.

use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use mpris_server::{LoopStatus, Metadata, PlaybackStatus, Player as MprisPlayer, Time, TrackId};

use super::App;
use crate::player::{Event, PlayState, Repeat};
use crate::{art, rt, APP_ID};

fn track_id(id: &str) -> TrackId {
    let clean: String = id.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    TrackId::try_from(format!("/dev/dickey/Stereo/track/{clean}")).unwrap_or(TrackId::NO_TRACK)
}

fn metadata(app: &App, art_url: Option<String>) -> Metadata {
    let Some(t) = app.player.current() else { return Metadata::new() };
    let mut b = Metadata::builder().trackid(track_id(&t.id)).title(t.title.clone()).artist([t.artist.clone()]);
    if let Some(a) = &t.album {
        b = b.album(a.clone());
    }
    let dur = app.player.duration_ms();
    if dur > 0 {
        b = b.length(Time::from_millis(dur as i64));
    }
    if let Some(u) = art_url {
        b = b.art_url(u);
    }
    b.build()
}

pub fn init(app: &Rc<App>) {
    let app = app.clone();
    glib::spawn_future_local(async move {
        let built = MprisPlayer::builder(APP_ID)
            .identity("Stereo")
            .desktop_entry(APP_ID)
            .can_raise(true)
            .can_quit(false)
            .can_play(true)
            .can_pause(true)
            .can_go_next(true)
            .can_go_previous(true)
            .can_seek(true)
            .build()
            .await;
        let mp = match built {
            Ok(p) => Rc::new(p),
            Err(e) => {
                eprintln!("stereo: MPRIS unavailable: {e}");
                return;
            }
        };
        {
            let p = app.player.clone();
            mp.connect_play_pause(move |_| p.toggle());
        }
        {
            let p = app.player.clone();
            mp.connect_play(move |_| p.play());
        }
        {
            let p = app.player.clone();
            mp.connect_pause(move |_| p.pause());
        }
        {
            let p = app.player.clone();
            mp.connect_stop(move |_| p.stop());
        }
        {
            let p = app.player.clone();
            mp.connect_next(move |_| p.next());
        }
        {
            let p = app.player.clone();
            mp.connect_previous(move |_| p.prev());
        }
        {
            let p = app.player.clone();
            mp.connect_seek(move |_, off| {
                let target = p.position_ms() as i64 + off.as_millis();
                p.seek_ms(target.max(0) as u64);
            });
        }
        {
            let p = app.player.clone();
            mp.connect_set_position(move |_, _, pos| p.seek_ms(pos.as_millis().max(0) as u64));
        }
        {
            let p = app.player.clone();
            mp.connect_set_shuffle(move |_, on| p.set_shuffle(on));
        }
        {
            let p = app.player.clone();
            mp.connect_set_loop_status(move |_, s| {
                p.set_repeat(match s {
                    LoopStatus::None => Repeat::Off,
                    LoopStatus::Track => Repeat::One,
                    LoopStatus::Playlist => Repeat::All,
                })
            });
        }
        {
            let w = app.window.clone();
            mp.connect_raise(move |_| w.present());
        }
        glib::spawn_future_local(mp.run());

        let sync = {
            let (app, mp) = (app.clone(), mp.clone());
            move |e: Event| {
                let (app, mp) = (app.clone(), mp.clone());
                match e {
                    Event::Position => mp.set_position(Time::from_millis(app.player.position_ms() as i64)),
                    Event::State => {
                        glib::spawn_future_local(async move {
                            let s = match app.player.state() {
                                PlayState::Playing => PlaybackStatus::Playing,
                                PlayState::Paused => PlaybackStatus::Paused,
                                PlayState::Stopped => PlaybackStatus::Stopped,
                            };
                            let _ = mp.set_playback_status(s).await;
                        });
                    }
                    Event::Modes => {
                        glib::spawn_future_local(async move {
                            let _ = mp.set_shuffle(app.player.shuffle()).await;
                            let _ = mp
                                .set_loop_status(match app.player.repeat() {
                                    Repeat::Off => LoopStatus::None,
                                    Repeat::One => LoopStatus::Track,
                                    Repeat::All => LoopStatus::Playlist,
                                })
                                .await;
                        });
                    }
                    Event::Track | Event::Queue => {
                        glib::spawn_future_local(async move {
                            let _ = mp.set_can_go_next(app.player.has_next()).await;
                            let _ = mp.set_can_go_previous(app.player.has_prev()).await;
                            let cur = app.player.current();
                            let client = app.client.borrow().clone();
                            let art_id = cur.as_ref().filter(|t| !t.is_dj()).and_then(|t| t.cover_art.clone());
                            // Notification listeners react to the first metadata change, so it must already carry
                            // the cover: use the disk cache if the cover is there, otherwise wait briefly for it.
                            let mut url = None;
                            if let (Some(client), Some(art_id)) = (client.clone(), art_id.clone()) {
                                let path = art::cache_path(client.server(), &art_id, 512);
                                let cached = std::fs::metadata(&path).map(|m| m.len() > 0).unwrap_or(false);
                                let have = cached || {
                                    let (c2, a2) = (client.clone(), art_id.clone());
                                    rt::net(async move {
                                        tokio::time::timeout(std::time::Duration::from_millis(1500), art::fetch_bytes(c2, a2, 512))
                                            .await
                                            .ok()
                                            .flatten()
                                            .is_some()
                                    })
                                    .await
                                };
                                if have && app.player.current().map(|c| c.id) == cur.as_ref().map(|c| c.id.clone()) {
                                    url = Some(format!("file://{}", path.display()));
                                }
                            }
                            if app.player.current().map(|c| c.id) != cur.as_ref().map(|c| c.id.clone()) {
                                return; // the track moved on while the cover was loading; its own event follows
                            }
                            let _ = mp.set_metadata(metadata(&app, url.clone())).await;
                            // Slow cover: the first emission went out without art, update when it arrives.
                            if let (None, Some(client), Some(art_id)) = (url, client.clone(), art_id) {
                                let (c2, a2) = (client.clone(), art_id.clone());
                                if rt::net(async move { art::fetch_bytes(c2, a2, 512).await }).await.is_some()
                                    && app.player.current().map(|c| c.id) == cur.as_ref().map(|c| c.id.clone())
                                {
                                    let path = art::cache_path(client.server(), &art_id, 512);
                                    let _ = mp.set_metadata(metadata(&app, Some(format!("file://{}", path.display())))).await;
                                }
                            }
                            // Warm the cache for the next song so its change usually finds the cover on disk.
                            if let Some(client) = client {
                                let next = app.player.index().and_then(|i| app.player.queue().get(i + 1).cloned());
                                if let Some(id) = next.filter(|t| !t.is_dj()).and_then(|t| t.cover_art) {
                                    rt::net(async move { art::fetch_bytes(client, id, 512).await }).await;
                                }
                            }
                        });
                    }
                    _ => {}
                }
            }
        };
        app.player.connect(sync);
    });
}
