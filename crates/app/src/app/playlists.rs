//! "Add to a playlist" from a card, a list row or the focused item (`p`): one picker over the page
//! with the user's own playlists of the item's own server and "New playlist". A playlist is the
//! user's own and is a write, so it needs `allow_server_writes` like every other one
//! (docs/WRITES.md); the call goes to the item's server only (a gateway keeps playlists of its own,
//! a Jellyfin server its own). The page's More menu has its own dialog for the same op.
use super::message::Message;
use super::{App, Load};
use crate::detail::playlist::PlaylistOp;
use crate::style;
use crate::task::run;
use crate::theme as t;
use crate::widget::{action_button, menu_row, mono};
use iced::widget::{column, container, mouse_area, opaque, space, text, text_input};
use iced::{Alignment, Element, Length, Task};
use nocturne_core::backend::Backend;
use nocturne_core::source::{Kind, Media};
use nocturne_jellyfin_user::UserClient;

const INPUT_ID: &str = "playlist-pick-name";

#[derive(Clone, Debug)]
pub enum PlMsg {
    /// The user's own playlists `(id, name)` of the item's server (`None`: the read failed).
    Own(Option<Vec<(String, String)>>),
    Input(String),
    /// An existing playlist, by its place in the list.
    Pick(usize),
    /// The typed name: an own playlist of that name, else a new one.
    Submit,
    Done(Result<(), &'static str>),
    Close,
    /// Debug builds: the picker with made-up playlists (screenshots without a server).
    #[cfg(debug_assertions)]
    Demo,
}

pub(super) struct PlPick {
    media: Media,
    own: Load<Vec<(String, String)>>,
    name: String,
    busy: bool,
    msg: Option<&'static str>,
}

/// Can this kind go into a playlist?
pub fn listable(k: Kind) -> bool {
    matches!(
        k,
        Kind::Movie
            | Kind::Series
            | Kind::Season
            | Kind::Episode
            | Kind::MusicAlbum
            | Kind::Audio
            | Kind::Video
    )
}

impl App {
    /// Open the picker for `m` (a card's "+", the `p` key).
    pub(super) fn open_plpick(&mut self, m: Media) -> Task<Message> {
        if !listable(m.kind) {
            self.toast("This can't go into a playlist.");
            return Task::none();
        }
        if matches!(self.catalog.backend(m.origin), Some(Backend::Local(_))) {
            self.toast("Playlists are kept by servers, not for local files.");
            return Task::none();
        }
        if self.dev || !self.settings.allow_server_writes {
            let off = self.writes_off();
            self.toast(off);
            return Task::none();
        }
        let Some(b) = self.catalog.backend(m.origin).cloned() else {
            self.toast("That source isn't available right now.");
            return Task::none();
        };
        self.plpick = Some(PlPick {
            media: m,
            own: Load::Loading,
            name: String::new(),
            busy: false,
            msg: None,
        });
        Task::batch([
            run(async move { b.own_playlists().await.ok() }, |r| {
                Message::Playlist(PlMsg::Own(r))
            }),
            iced::widget::operation::focus(INPUT_ID),
        ])
    }

    pub(super) fn plpick_msg(&mut self, m: PlMsg) -> Task<Message> {
        #[cfg(debug_assertions)]
        if matches!(m, PlMsg::Demo) {
            let own = ["Weekend films", "Short ones", "Later"];
            self.plpick = Some(PlPick {
                media: Media::from_item(&nocturne_jellyfin::Item {
                    name: "Midnight Harbor".into(),
                    kind: "Movie".into(),
                    ..Default::default()
                }),
                own: Load::Ready(own.map(|n| (n.into(), n.into())).to_vec()),
                name: String::new(),
                busy: false,
                msg: None,
            });
            return Task::none();
        }
        let Some(p) = self.plpick.as_mut() else {
            return Task::none();
        };
        match m {
            PlMsg::Own(r) => p.own = r.map_or(Load::Failed, Load::Ready),
            PlMsg::Input(s) if !p.busy => {
                p.name = s;
                p.msg = None;
            }
            PlMsg::Input(_) => {}
            PlMsg::Pick(i) => {
                let name = match &p.own {
                    Load::Ready(v) => v.get(i).map(|o| o.1.clone()),
                    _ => None,
                };
                if let Some(n) = name {
                    p.name = n;
                    return self.plpick_go();
                }
            }
            PlMsg::Submit => return self.plpick_go(),
            PlMsg::Done(Ok(())) => {
                self.plpick = None;
                self.toast("Added to the playlist.");
            }
            PlMsg::Done(Err(e)) => {
                p.busy = false;
                p.msg = Some(e);
            }
            PlMsg::Close => self.plpick = None,
            #[cfg(debug_assertions)]
            PlMsg::Demo => {}
        }
        Task::none()
    }

    fn plpick_go(&mut self) -> Task<Message> {
        let Some(p) = self.plpick.as_mut() else {
            return Task::none();
        };
        let name = p.name.trim().to_string();
        if p.busy || name.is_empty() {
            return Task::none();
        }
        // The switch is read again here: it may have been turned off with the picker open.
        let Some((url, s)) = self
            .sessions
            .get(&p.media.origin)
            .filter(|_| self.settings.allow_server_writes && !self.dev)
        else {
            p.msg = Some(if self.dev {
                "Developer token mode is read-only."
            } else {
                nocturne_core::sync::NEED_WRITES
            });
            return Task::none();
        };
        let Ok(client) = UserClient::from_session(url, s) else {
            p.msg = Some("That source isn't available right now.");
            return Task::none();
        };
        let own = match &p.own {
            Load::Ready(v) => v.clone(),
            _ => vec![],
        };
        p.busy = true;
        let op = PlaylistOp::Add {
            ids: vec![p.media.id.clone()],
            name,
            own,
        };
        run(crate::detail::perform_playlist(client, op), |r| {
            Message::Playlist(PlMsg::Done(r))
        })
    }

    pub(super) fn plpick_overlay(&self) -> Element<'_, Message> {
        let Some(p) = &self.plpick else {
            return space().into();
        };
        let mut list = column![].spacing(t::S1);
        match &p.own {
            Load::Loading => {
                list = list.push(
                    text("Reading your playlists...")
                        .size(t::BODY)
                        .color(t::text_secondary()),
                );
            }
            Load::Failed => {
                list = list.push(
                    text("Your playlists couldn't be read. You can still start a new one.")
                        .size(t::BODY)
                        .color(t::text_secondary()),
                );
            }
            Load::Ready(v) if v.is_empty() => {
                list = list.push(
                    text("You have no playlists on this server yet.")
                        .size(t::BODY)
                        .color(t::text_secondary()),
                );
            }
            Load::Ready(v) => {
                for (i, (_, name)) in v.iter().enumerate() {
                    list = list.push(menu_row(
                        text(name.clone()).size(t::BODY),
                        false,
                        p.busy,
                        Message::Playlist(PlMsg::Pick(i)),
                    ));
                }
            }
        }
        let mut col = column![
            mono("ADD TO A PLAYLIST"),
            text(p.media.title.clone())
                .size(t::HEADING)
                .font(t::bold())
                .wrapping(text::Wrapping::None),
            list,
            space().height(t::S2),
            mono("OR A NEW PLAYLIST"),
            text_input("New playlist name", &p.name)
                .id(INPUT_ID)
                .on_input_maybe((!p.busy).then_some(|s| Message::Playlist(PlMsg::Input(s))))
                .on_submit(Message::Playlist(PlMsg::Submit))
                .padding(t::S3)
                .size(t::BODY)
                .style(style::input),
        ]
        .spacing(t::S3);
        if let Some(m) = p.msg {
            col = col.push(text(m).size(t::BODY).color(t::danger()));
        }
        col = col.push(
            iced::widget::row![
                space().width(Length::Fill),
                action_button(
                    "Cancel",
                    false,
                    false,
                    false,
                    p.busy,
                    Message::Playlist(PlMsg::Close)
                ),
                action_button(
                    "Add",
                    true,
                    false,
                    false,
                    p.busy || p.name.trim().is_empty(),
                    Message::Playlist(PlMsg::Submit)
                ),
            ]
            .spacing(t::S2),
        );
        let panel = container(iced::widget::scrollable(col).style(style::scroll))
            .width(440)
            .max_height((self.win.height - 96.0).max(200.0))
            .padding(t::S6)
            .style(style::panel);
        mouse_area(
            container(opaque(panel))
                .center(Length::Fill)
                .align_x(Alignment::Center)
                .style(style::scrim),
        )
        .on_press(Message::Playlist(PlMsg::Close))
        .into()
    }
}
