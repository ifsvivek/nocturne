//! Requests sent to the active NOCTURNE server (module `requests`) instead of the list on this computer: fetching and cancelling them, the status they show, and the one-time offer to send the entries of `wishlist.json` along. Rules are `nocturne_core::server_requests`. A request is sent only by the Request button of the dialog (`nat_confirm`) and the confirmed migration dialog; it is a change to the user's own server, so like the other NOCTURNE server pages it is not behind `allow_server_writes` (docs/WRITES.md). No admin confirmation token is involved. No new background loop: the existing poll chain, the page opening and the server's request events refresh the list.
use super::App;
use super::discover::Msg;
use super::message::Message;
use crate::task::run;
use iced::Task;
use nocturne_core::requests::Badge;
use nocturne_core::server::RequestStatus;
use nocturne_core::server_client::Error;
use nocturne_core::server_requests as sr;

/// The migration dialog.
pub(super) enum Mig {
    Ask,
    Sending,
    Failed(String),
}

/// Why the server's list is not used: its module is off, or the account may not request.
pub(super) fn denied(e: &Error) -> bool {
    matches!(e, Error::Off | Error::Status(403, _))
}

impl App {
    /// Read the server's requests (the user's own, or everyone's for an administrator).
    pub(super) fn srv_fetch(&self) -> Task<Message> {
        if !self.srv_module() {
            return Task::none();
        }
        let Some(c) = self.ns_client() else {
            return Task::none();
        };
        run(async move { c.requests().await }, |r| {
            Message::Discover(Msg::SrvList(r))
        })
    }

    /// The server's request for a title as a card badge. A declined one does not stop a new ask.
    pub(super) fn srv_badge(&self, tv: bool, tmdb: u64) -> Option<Badge> {
        if !self.srv_on() {
            return None;
        }
        self.rq
            .disc
            .srv
            .iter()
            .filter(|r| r.status != RequestStatus::Declined)
            .filter(|r| (r.kind != nocturne_core::server::types::MediaKind::Movie) == tv)
            .filter(|r| r.ids.tmdb == Some(tmdb))
            .max_by_key(|r| r.id)
            .map(|r| sr::badge(r.status))
    }

    /// What the Requests page says about where the list lives, when it is the local one.
    pub(super) fn srv_note(&self) -> Option<String> {
        let name = self.ns.active_name();
        if let Some(why) = &self.rq.disc.srv_denied
            && self.srv_module()
        {
            return Some(format!("{why} These requests are kept on this computer."));
        }
        self.ns.module_off("requests").then(|| {
            format!("The requests module of {name} is switched off. These requests are kept on this computer.")
        })
    }

    fn srv_denial(&self, e: &Error) -> String {
        let name = self.ns.active_name();
        match e {
            Error::Off => format!("The requests module of {name} is switched off."),
            _ => format!("Your account on {name} may not make requests."),
        }
    }

    /// The local entries the migration offers (none once dismissed for this run).
    pub(super) fn srv_migratable(&self) -> usize {
        let d = &self.rq.disc;
        if !self.srv_on() || d.mig_later {
            return 0;
        }
        sr::migratable(&d.wish.entries, &d.srv).len()
    }

    pub(super) fn srv_msg(&mut self, m: Msg) -> Task<Message> {
        match m {
            Msg::SrvList(Ok(v)) => {
                let d = &mut self.rq.disc;
                let title_of = |id| d.srv.iter().find(|r| r.id == id).map(|r| r.status);
                let ready: Vec<String> = v
                    .iter()
                    .filter(|r| {
                        r.status == RequestStatus::Available
                            && title_of(r.id).is_some_and(|s| s != RequestStatus::Available)
                    })
                    .map(|r| r.name.clone())
                    .collect();
                d.srv = v;
                d.srv_denied = None;
                for n in ready {
                    self.toast(format!("\u{201C}{n}\u{201D} is ready."));
                }
            }
            Msg::SrvList(Err(e)) => {
                if denied(&e) {
                    self.rq.disc.srv_denied = Some(self.srv_denial(&e));
                }
            }
            Msg::SrvCancel(id) => {
                let Some(c) = self.ns_client() else {
                    return Task::none();
                };
                return run(async move { c.cancel_request(id).await }, |r| {
                    Message::Discover(Msg::SrvCancelled(r))
                });
            }
            Msg::SrvCancelled(r) => {
                match r {
                    Ok(()) => self.toast("Request cancelled."),
                    Err(e) => self.toast(e.to_string()),
                }
                return self.srv_fetch();
            }
            Msg::MigAsk => self.rq.disc.mig = Some(Mig::Ask),
            Msg::MigClose => self.rq.disc.mig = None,
            Msg::MigLater => {
                self.rq.disc.mig_later = true;
                self.rq.disc.mig = None;
            }
            Msg::MigGo => {
                let d = &mut self.rq.disc;
                if !matches!(d.mig, Some(Mig::Ask | Mig::Failed(_))) {
                    return Task::none();
                }
                let Some(c) = self.ns_client() else {
                    return Task::none();
                };
                let d = &mut self.rq.disc;
                let todo: Vec<_> = sr::migratable(&d.wish.entries, &d.srv)
                    .into_iter()
                    .cloned()
                    .collect();
                d.mig = Some(Mig::Sending);
                // One at a time; the first refusal (quota, no permission) stops the rest.
                return run(
                    async move {
                        let mut sent = vec![];
                        for e in todo {
                            match c.request(&sr::new_request(&e)).await {
                                Ok(_) => sent.push((e.tv, e.tmdb)),
                                Err(err) => return (sent, Some(err)),
                            }
                        }
                        (sent, None)
                    },
                    |(s, e)| Message::Discover(Msg::MigDone(s, e)),
                );
            }
            Msg::MigDone(sent, err) => {
                let d = &mut self.rq.disc;
                let n = sent.len();
                d.wish.entries.retain(|e| !sent.contains(&e.key()));
                self.wish_save();
                match err {
                    None => {
                        self.rq.disc.mig = None;
                        self.toast(format!("Sent {n} requests to your server."));
                    }
                    Some(e) => {
                        let why = if denied(&e) {
                            self.srv_denial(&e)
                        } else {
                            e.to_string()
                        };
                        self.rq.disc.mig =
                            Some(Mig::Failed(format!("Sent {n}, then stopped: {why}")));
                    }
                }
                return self.srv_fetch();
            }
            _ => {}
        }
        Task::none()
    }
}
