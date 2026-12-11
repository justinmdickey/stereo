//! Cover art: async fetch, disk cache under the XDG cache dir, drawn placeholder.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::rc::Rc;
use std::sync::OnceLock;

use gtk::prelude::*;
use gtk::{gdk, glib};
use sha2::{Digest, Sha256};
use tokio::sync::Semaphore;

use crate::api::Client;
use crate::{config, rt};

/// Navidrome answers `getCoverArt` for an album with no artwork with its own placeholder image
/// instead of an error. Its bytes are constant, so detect them (size + sha256) and treat them as
/// "no cover", so Stereo's own placeholder is drawn. Hashes from Navidrome v0.64.2.
const NAVIDROME_PLACEHOLDERS: [(usize, &str); 2] = [
    (69_228, "273a4dbd61dfbb0a12d5d8ffe780eb7a3d4d000bc9771c5411cc70ae4dfa8a1f"),
    (546, "521259c652af6d43cb124876106258d93b6b6f7fbe7ad2c73e8345875afe4dcf"),
];

pub fn is_navidrome_placeholder(bytes: &[u8]) -> bool {
    NAVIDROME_PLACEHOLDERS.iter().any(|(len, hash)| bytes.len() == *len && sha256_hex(bytes) == *hash)
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// Cache file name: keyed by server + cover id + size, never by URL (the URL carries a token).
pub fn cache_key(server: &str, id: &str, size: u32) -> String {
    sha256_hex(format!("{server}\n{id}\n{size}").as_bytes())[..32].to_string()
}

fn semaphore() -> &'static Semaphore {
    static S: OnceLock<Semaphore> = OnceLock::new();
    S.get_or_init(|| Semaphore::new(6))
}

/// Bytes of the cover, from disk cache or the server. `None` = no cover art.
pub async fn fetch_bytes(client: Client, id: String, size: u32) -> Option<Vec<u8>> {
    let path = config::cache_dir().join(format!("{}.img", cache_key(client.server(), &id, size)));
    if let Ok(b) = fs::read(&path) {
        if !b.is_empty() {
            return Some(b);
        }
    }
    let _permit = semaphore().acquire().await.ok()?;
    let resp = client.http().get(client.cover_art_url(&id, Some(size))).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let bytes = resp.bytes().await.ok()?.to_vec();
    if bytes.is_empty() || is_navidrome_placeholder(&bytes) {
        return None;
    }
    config::write_atomic(&path, &bytes);
    Some(bytes)
}

thread_local! {
    static MEM: RefCell<HashMap<String, Option<gdk::Texture>>> = RefCell::new(HashMap::new());
    static PLACEHOLDER: gdk::Texture =
        gdk::Texture::from_bytes(&glib::Bytes::from_static(include_bytes!("../assets/no-cover.png")))
            .expect("embedded placeholder");
}

pub fn placeholder() -> gdk::Texture {
    PLACEHOLDER.with(|t| t.clone())
}

/// Texture for a cover id (memory cache first). `None` = the server has no art for it.
pub async fn texture(client: &Client, id: &str, size: u32) -> Option<gdk::Texture> {
    let key = cache_key(client.server(), id, size);
    if let Some(hit) = MEM.with(|m| m.borrow().get(&key).cloned()) {
        return hit;
    }
    let bytes = rt::net(fetch_bytes(client.clone(), id.to_string(), size)).await;
    let tex = bytes.and_then(|b| gdk::Texture::from_bytes(&glib::Bytes::from_owned(b)).ok());
    MEM.with(|m| {
        let mut m = m.borrow_mut();
        if m.len() > 400 {
            m.clear();
        }
        m.insert(key, tex.clone());
    });
    tex
}

/// Album art is always square. A texture is wrapped in this paintable, which reports a 1:1 aspect
/// ratio and a fixed intrinsic size, and draws the texture centre-cropped ("cover"). The widget
/// that shows it is therefore square at any size, whatever the source image's proportions.
mod square {
    use std::cell::{Cell, RefCell};

    use gtk::prelude::*;
    use gtk::subclass::prelude::*;
    use gtk::{gdk, glib, graphene};

    mod imp {
        use super::*;

        #[derive(Default)]
        pub struct SquareArt {
            pub texture: RefCell<Option<gdk::Texture>>,
            pub size: Cell<i32>,
            /// fixed-size covers report no aspect ratio, so a parent's width never inflates their height
            pub fixed: Cell<bool>,
        }

        #[glib::object_subclass]
        impl ObjectSubclass for SquareArt {
            const NAME: &'static str = "StereoSquareArt";
            type Type = super::SquareArt;
            type ParentType = glib::Object;
            type Interfaces = (gdk::Paintable,);
        }

        impl ObjectImpl for SquareArt {}

        impl PaintableImpl for SquareArt {
            fn intrinsic_width(&self) -> i32 {
                self.size.get()
            }
            fn intrinsic_height(&self) -> i32 {
                self.size.get()
            }
            fn intrinsic_aspect_ratio(&self) -> f64 {
                if self.fixed.get() {
                    0.0
                } else {
                    1.0
                }
            }
            fn snapshot(&self, snapshot: &gdk::Snapshot, width: f64, height: f64) {
                let Some(snapshot) = snapshot.downcast_ref::<gtk::Snapshot>() else { return };
                let Some(tex) = self.texture.borrow().clone() else { return };
                let (tw, th) = (tex.width() as f64, tex.height() as f64);
                if tw <= 0.0 || th <= 0.0 || width <= 0.0 || height <= 0.0 {
                    return;
                }
                let scale = (width / tw).max(height / th);
                let (dw, dh) = (tw * scale, th * scale);
                snapshot.push_clip(&graphene::Rect::new(0.0, 0.0, width as f32, height as f32));
                tex.snapshot(snapshot, dw, dh);
                snapshot.pop();
            }
        }
    }

    glib::wrapper! {
        pub struct SquareArt(ObjectSubclass<imp::SquareArt>) @implements gdk::Paintable;
    }

    impl SquareArt {
        pub fn new(texture: &gdk::Texture, size: i32, fixed: bool) -> Self {
            let o: Self = glib::Object::new();
            o.imp().fixed.set(fixed);
            *o.imp().texture.borrow_mut() = Some(texture.clone());
            o.imp().size.set(size.max(1));
            o
        }

        /// Change the intrinsic size (a size class resized the cover) and tell the widget showing it.
        pub fn set_size(&self, size: i32) {
            if self.imp().size.get() != size.max(1) {
                self.imp().size.set(size.max(1));
                gdk::prelude::PaintableExt::invalidate_size(self);
            }
        }
    }
}

/// Show `tex` (or the placeholder) in `pic`, squared. The intrinsic size is the widget's requested
/// size, or half the fetched pixel size for flexible tiles.
fn show(pic: &gtk::Picture, tex: &gdk::Texture, px: u32) {
    let req = pic.width_request();
    let size = if req > 0 { req } else { (px / 2).max(48) as i32 };
    pic.set_paintable(Some(&square::SquareArt::new(tex, size, req > 0 && pic.height_request() > 0)));
}

/// Resize a fixed-size cover (`cover(size)`) after the fact, e.g. when the window's size class changes.
pub fn set_cover_size(pic: &gtk::Picture, size: i32) {
    pic.set_size_request(size, size);
    if let Some(sq) = pic.paintable().and_downcast::<square::SquareArt>() {
        sq.set_size(size);
    }
}

/// Show a fetched texture in a fixed-size cover (`cover(size)`), squared.
pub fn show_texture(pic: &gtk::Picture, tex: &gdk::Texture, px: u32) {
    show(pic, tex, px);
}

/// Texture for a remote image URL (Discover covers: coverartarchive.org, no Navidrome involved). Disk cache keyed by the
/// URL's hash (these URLs carry no token). `None` = unreachable, not an image, or empty. Decoding happens here on the
/// caller's (main) thread; the download runs on the network runtime.
pub async fn url_texture(client: &Client, url: &str) -> Option<gdk::Texture> {
    let key = format!("url-{}", &sha256_hex(url.as_bytes())[..32]);
    if let Some(hit) = MEM.with(|m| m.borrow().get(&key).cloned()) {
        return hit;
    }
    let (http, u) = (client.http().clone(), url.to_string());
    let path = config::cache_dir().join(format!("{key}.img"));
    let bytes = rt::net(async move {
        if let Ok(b) = fs::read(&path) {
            if !b.is_empty() {
                return Some(b);
            }
        }
        let _permit = semaphore().acquire().await.ok()?;
        let resp = http.get(&u).send().await.ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let b = resp.bytes().await.ok()?.to_vec();
        if b.is_empty() {
            return None;
        }
        config::write_atomic(&path, &b);
        Some(b)
    })
    .await;
    let tex = bytes.and_then(|b| gdk::Texture::from_bytes(&glib::Bytes::from_owned(b)).ok())?;
    MEM.with(|m| {
        let mut m = m.borrow_mut();
        if m.len() > 400 {
            m.clear();
        }
        m.insert(key, Some(tex.clone())); // failures are not remembered, so a refresh retries them
    });
    Some(tex)
}

pub fn show_placeholder(pic: &gtk::Picture) {
    show(pic, &placeholder(), 0);
}

/// A square cover widget of `size` logical pixels, showing the placeholder until art arrives.
pub fn cover(size: i32) -> gtk::Picture {
    let pic = cover_flex();
    pic.set_size_request(size, size);
    pic.set_halign(gtk::Align::Center);
    pic.set_valign(gtk::Align::Center);
    show_placeholder(&pic);
    pic
}

/// A cover that stretches to the width it is given (and is square at that width).
pub fn cover_flex() -> gtk::Picture {
    let pic = gtk::Picture::new();
    pic.set_content_fit(gtk::ContentFit::Cover);
    pic.set_can_shrink(true);
    pic.add_css_class("cover");
    show_placeholder(&pic);
    pic
}

/// Wrap a flexible cover in a 1:1 frame so the tile is exactly as tall as it is wide, whatever
/// height-for-width negotiation the parent does.
pub fn square_frame(pic: &gtk::Picture, min: i32) -> gtk::AspectFrame {
    let f = gtk::AspectFrame::new(0.0, 0.5, 1.0, false);
    // list/grid views size rows from the minimum height, so the frame needs a real minimum
    f.set_size_request(min, min);
    f.set_hexpand(true);
    f.set_child(Some(pic));
    f
}

/// Load `art_id` into `pic` (no-op for `None`). `px` is the size to request from the server.
pub fn load_into(pic: &gtk::Picture, client: &Client, art_id: Option<&str>, px: u32) {
    load_tracked(pic, client, art_id, px, &Rc::new(RefCell::new(String::new())));
}

/// Like `load_into`, for recycled list widgets: `current` holds the id this widget wants now, so a
/// slow fetch for an item the widget has since been rebound away from is dropped.
pub fn load_tracked(pic: &gtk::Picture, client: &Client, art_id: Option<&str>, px: u32, current: &Rc<RefCell<String>>) {
    let id = art_id.filter(|s| !s.is_empty()).map(str::to_string).unwrap_or_default();
    *current.borrow_mut() = id.clone();
    show_placeholder(pic);
    if id.is_empty() {
        return;
    }
    let weak = pic.downgrade();
    let client = client.clone();
    let current = current.clone();
    glib::spawn_future_local(async move {
        if let Some(tex) = texture(&client, &id, px).await {
            if let Some(pic) = weak.upgrade() {
                if *current.borrow() == id {
                    show(&pic, &tex, px);
                }
            }
        }
    });
}

/// Artist photo for a round avatar: the initials stay while it loads and when the server has no image (or only
/// Navidrome's placeholder, which `fetch_bytes` rejects). `current` guards recycled widgets like `load_tracked`.
pub fn load_avatar(avatar: &adw::Avatar, client: &Client, art_id: Option<&str>, px: u32, current: &Rc<RefCell<String>>) {
    let id = art_id.filter(|s| !s.is_empty()).map(str::to_string).unwrap_or_default();
    *current.borrow_mut() = id.clone();
    avatar.set_custom_image(None::<&gdk::Paintable>);
    if id.is_empty() {
        return;
    }
    let weak = avatar.downgrade();
    let client = client.clone();
    let current = current.clone();
    glib::spawn_future_local(async move {
        if let Some(tex) = texture(&client, &id, px).await {
            if let Some(avatar) = weak.upgrade() {
                if *current.borrow() == id {
                    avatar.set_custom_image(Some(&tex));
                }
            }
        }
    });
}

/// Where a cover of `size` is cached on disk (it exists once `fetch_bytes` has succeeded).
pub fn cache_path(server: &str, id: &str, size: u32) -> std::path::PathBuf {
    config::cache_dir().join(format!("{}.img", cache_key(server, id, size)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_key_ignores_tokens_and_varies_by_size() {
        let a = cache_key("http://s", "al-1", 300);
        assert_eq!(a, cache_key("http://s", "al-1", 300));
        assert_ne!(a, cache_key("http://s", "al-1", 600));
        assert_ne!(a, cache_key("http://t", "al-1", 300));
        assert_eq!(a.len(), 32);
    }

    #[test]
    fn placeholder_detection_needs_exact_match() {
        assert!(!is_navidrome_placeholder(&[0u8; 546]));
        assert!(!is_navidrome_placeholder(b"jpeg"));
    }
}
