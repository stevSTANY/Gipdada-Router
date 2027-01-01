//! « Internet marche mal ? » : teste le PC, sa liaison, la box, Internet puis le DNS, et dit en une phrase d'où vient le problème.
use super::*;
use std::net::Ipv4Addr;

/// Serveurs publics qui répondent toujours : Google, Quad9 et OpenDNS. Un seul en panne ne fait pas croire à une coupure.
/// Pas 1.1.1.1 : certaines box y répondent elles-mêmes, même sans Internet.
pub const TEMOINS: [Ipv4Addr; 3] = [Ipv4Addr::new(8, 8, 8, 8), Ipv4Addr::new(9, 9, 9, 9), Ipv4Addr::new(208, 67, 222, 222)];
const ATTENTE: Duration = Duration::from_millis(1500);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Etat { Attente, Encours, Bon, Moyen, Mauvais }

/// Série de pings : envoyés, revenus, temps moyen.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Pings { pub envoyes: u32, pub recus: u32, pub ms: u32 }
impl Pings {
    fn serie(vers: Ipv4Addr, n: u32) -> Self {
        let l: Vec<u32> = (0..n).filter_map(|i| { if i > 0 { thread::sleep(Duration::from_millis(80)); } reseau::ping(vers, 1000) }).collect();
        Self { envoyes: n, recus: l.len() as u32, ms: l.iter().sum::<u32>() / (l.len() as u32).max(1) }
    }
    /// Part perdue, en pour cent. Aucun retour : le ping est sans doute filtré, ça ne dit rien.
    fn perte(&self) -> u32 { if self.recus == 0 || self.envoyes == 0 { 0 } else { 100 - self.recus * 100 / self.envoyes } }
}

/// Tout ce qui a été mesuré.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mesures {
    /// Adresse de la box. None : ce PC n'est relié à aucun réseau.
    pub box_: Option<Ipv4Addr>,
    /// (en Wi-Fi ?, Mb/s)
    pub lien: Option<(bool, u32)>,
    /// Signal de ce PC, vu par un routeur de l'app.
    pub signal: Option<i64>,
    pub vers_box: Pings,
    pub box_repond: bool,
    pub vers_internet: Pings,
    pub internet: bool,
    pub dns: bool,
    /// Ce que dit la box : connectée ou non.
    pub box_dit: Option<bool>,
}

impl Mesures {
    fn wifi(&self) -> bool { self.lien.is_some_and(|l| l.0) }
    fn liaison(&self) -> Etat {
        if self.vers_box.perte() >= 20 || self.signal.is_some_and(|s| s < -75) || self.vers_box.recus > 0 && self.vers_box.ms > 40 { Etat::Moyen } else { Etat::Bon }
    }
    /// 10 ou 100 Mb/s sur un câble : une paire abîmée, ou une vieille prise.
    fn cable_lent(&self) -> bool { self.lien.is_some_and(|l| !l.0 && (1..=100).contains(&l.1)) }

    /// (gravité, d'où vient le problème, quoi faire)
    pub fn verdict(&self) -> (Etat, String, String) {
        let v = |e, a: &str, b: &str| (e, a.to_string(), b.to_string());
        if self.box_.is_none() { return v(Etat::Mauvais, tr("Ce PC n'est relié à aucune box.", "This PC is not connected to any router."), tr("Vérifie que le Wi-Fi est allumé et connecté, ou que le câble est bien branché.", "Check that Wi-Fi is on and connected, or that the cable is plugged in.")); }
        if !self.box_repond && !self.internet {
            return if self.wifi() { v(Etat::Mauvais, tr("Ce PC n'arrive pas à joindre la box en Wi-Fi.", "This PC cannot reach the router over Wi-Fi."), tr("Rapproche-toi de la box ou reconnecte le Wi-Fi. Si les autres appareils sont coupés aussi, regarde si la box est bien allumée.", "Move closer to the router or reconnect the Wi-Fi. If other devices are cut off too, check that the router is on.")) }
                else { v(Etat::Mauvais, tr("Ce PC n'arrive pas à joindre la box par le câble.", "This PC cannot reach the router through the cable."), tr("Essaie un autre câble ou une autre prise, et regarde si la box est bien allumée.", "Try another cable or port, and check that the router is on.")) };
        }
        if !self.internet {
            return v(Etat::Mauvais, tr("La box répond, mais Internet est coupé.", "The router answers, but the Internet is down."), if self.box_dit == Some(true) { tr("La box se croit pourtant connectée : la panne est sans doute chez l'opérateur, ou un pare-feu bloque ce PC.", "Yet the router thinks it is connected: the fault is probably at the provider, or a firewall is blocking this PC.") }
                else { tr("La coupure est entre la box et l'opérateur. Regarde les voyants et la prise de la box, puis appelle l'opérateur si ça dure.", "The fault is between the router and the provider. Check the router's lights and socket, then call the provider if it lasts.") });
        }
        if !self.dns { return v(Etat::Mauvais, tr("Internet marche, mais le DNS ne répond pas : les sites ne s'ouvrent pas par leur nom.", "The Internet works, but DNS does not answer: sites cannot be opened by name."), tr("Le DNS est l'annuaire d'Internet. Vérifie les serveurs DNS réglés sur ce PC et sur la box, ou un VPN.", "DNS is the Internet's phone book. Check the DNS servers set on this PC and on the router, or a VPN.")); }
        if self.liaison() == Etat::Moyen {
            return if self.wifi() { v(Etat::Moyen, tr("Internet marche, mais le Wi-Fi entre ce PC et la box est mauvais.", "The Internet works, but the Wi-Fi between this PC and the router is poor."), tr("Rapproche-toi, passe en 5 GHz ou change le canal du Wi-Fi. Un câble règle le problème à coup sûr.", "Move closer, switch to 5 GHz or change the Wi-Fi channel. A cable will fix it for certain.")) }
                else { v(Etat::Moyen, tr("Internet marche, mais la liaison entre ce PC et la box est mauvaise.", "The Internet works, but the link between this PC and the router is poor."), tr("Essaie un autre câble ou une autre prise. La box peut aussi être très occupée.", "Try another cable or port. The router may also be very busy.")) };
        }
        if self.vers_internet.perte() >= 20 || self.vers_internet.recus > 0 && self.vers_internet.ms > 150 { return v(Etat::Moyen, tr("La box répond bien, mais Internet est lent ou instable derrière elle.", "The router answers well, but the Internet beyond it is slow or unstable."), tr("Un gros téléchargement à la maison peut suffire. Sinon, c'est chez l'opérateur : la liste des coupures peut servir de preuve.", "A large download at home can be enough. Otherwise it is at the provider: the outage list can serve as proof.")); }
        if self.cable_lent() { return v(Etat::Moyen, &f!("Tout répond, mais le câble de ce PC ne passe qu'à {} Mb/s." => "Everything answers, but this PC's cable only runs at {} Mb/s.", self.lien.map_or(0, |l| l.1)), tr("Souvent un câble abîmé : essaies-en un autre. Une vieille prise peut aussi en être la cause.", "Often a damaged cable: try another one. An old port can also be the cause.")); }
        v(Etat::Bon, tr("Tout répond bien, de ce PC jusqu'à Internet.", "Everything answers well, from this PC to the Internet."), tr("Si un seul site pose problème, il vient sans doute du site. Le test de débit, plus bas, dit si Internet est lent.", "If only one site has trouble, the site itself is probably at fault. The speed test below tells whether the Internet is slow."))
    }

    /// Ligne de chaque étape, dans l'ordre : PC, liaison, box, Internet, DNS.
    fn etape(&self, n: usize) -> (Etat, String) {
        let si = |b| if b { Etat::Bon } else { Etat::Mauvais };
        match n {
            0 => (si(self.box_.is_some()), if self.box_.is_some() { tr("Relié à un réseau", "Connected to a network") } else { tr("Aucun réseau", "No network") }.into()),
            1 => {
                let mut l = vec![match self.lien { Some((true, _)) => "Wi-Fi", Some(_) => tr("Câble", "Cable"), None => tr("Liaison inconnue", "Unknown link") }.to_string()];
                if let Some((_, m)) = self.lien.filter(|l| l.1 > 0) { l.push(debit(m)); }
                if let Some(s) = self.signal { l.push(format!("signal {s} dBm")); }
                if self.vers_box.perte() > 0 { l.push(f!("{} % perdu" => "{}% lost", self.vers_box.perte())); }
                (if !self.box_repond && !self.internet { Etat::Mauvais } else if self.cable_lent() { Etat::Moyen } else { self.liaison() }, l.join("  ·  "))
            }
            2 => if self.box_repond { (Etat::Bon, if self.vers_box.recus > 0 { f!("Répond en {} ms" => "Answers in {} ms", self.vers_box.ms.max(1)) } else { tr("Répond", "Answers").into() }) }
                // Certaines box ignorent le ping : si Internet passe, elle marche.
                else if self.internet { (Etat::Bon, tr("Ne répond pas au test, mais Internet passe", "Does not answer the test, but the Internet works").into()) } else { (Etat::Mauvais, tr("Ne répond pas", "No answer").into()) },
            3 => if !self.internet { (Etat::Mauvais, tr("Aucune réponse", "No answer").into()) } else {
                let p = self.vers_internet;
                let mut t = if p.recus > 0 { f!("Répond en {} ms" => "Answers in {} ms", p.ms.max(1)) } else { tr("Répond", "Answers").into() };
                if p.perte() > 0 { t += &f!("  ·  {} % perdu" => "  ·  {}% lost", p.perte()); }
                (if p.perte() >= 20 || p.ms > 150 { Etat::Moyen } else { Etat::Bon }, t)
            },
            _ => (si(self.dns), if self.dns { tr("Répond", "Answers") } else { tr("Ne répond pas", "No answer") }.into()),
        }
    }
}

/// Au moins un témoin répond-il ? Un ping, sinon une connexion : certains réseaux bloquent le ping.
pub fn internet() -> bool {
    TEMOINS.map(|a| thread::spawn(move || reseau::ping(a, 1500).is_some() || reseau::repond(a, 443, ATTENTE))).into_iter().fold(false, |ok, t| t.join().unwrap_or(false) || ok)
}

pub fn box_repond(ip: Ipv4Addr) -> bool { reseau::ping(ip, 1000).is_some() || [80, 443, 53].iter().any(|p| reseau::repond(ip, *p, Duration::from_millis(700))) }

enum Evt { Etape(usize, Etat, String), Fini(Box<Mesures>) }

#[derive(Default)]
pub struct Diagnostic { rx: Option<Receiver<Evt>>, etapes: Vec<(Etat, String)>, pub resultat: Option<Mesures> }

impl Diagnostic {
    pub fn encours(&self) -> bool { self.rx.is_some() }

    /// `connue` : la box d'après l'app, si Windows n'en donne pas (VPN).
    pub fn lancer(&mut self, connue: Option<Ipv4Addr>, signal: Option<i64>, box_dit: Option<bool>, reveiller: impl Fn() + Send + 'static) {
        if self.encours() { return; }
        let (tx, rx) = channel();
        (self.rx, self.resultat, self.etapes) = (Some(rx), None, vec![(Etat::Attente, String::new()); 5]);
        self.etapes[0].0 = Etat::Encours;
        thread::spawn(move || {
            let mut m = Mesures { box_: reseau::passerelle().or(connue.filter(|_| !reseau::cartes().is_empty())), signal, box_dit, ..Default::default() };
            let dire = |n: usize, m: &Mesures| { let (e, t) = m.etape(n); let _ = tx.send(Evt::Etape(n, e, t)); reveiller(); };
            dire(0, &m);
            if let Some(ip) = m.box_ {
                m.lien = reseau::lien(ip);
                m.vers_box = Pings::serie(ip, 10);
                m.box_repond = m.vers_box.recus > 0 || box_repond(ip);
                m.internet = internet();
                dire(1, &m);
                dire(2, &m);
                if m.internet { m.vers_internet = TEMOINS.iter().map(|a| Pings::serie(*a, 10)).find(|p| p.recus > 0).unwrap_or_default(); }
                dire(3, &m);
                m.dns = m.internet && ["example.com", "wikipedia.org"].iter().any(|n| reseau::dns(n));
                if m.internet { dire(4, &m); }
            }
            let _ = tx.send(Evt::Fini(Box::new(m)));
            reveiller();
        });
    }

    pub fn suivre(&mut self) {
        while let Some(e) = self.rx.as_ref().and_then(|r| r.try_recv().ok()) {
            match e {
                Evt::Etape(n, e, t) => { self.etapes[n] = (e, t); if let Some(s) = self.etapes.get_mut(n + 1).filter(|s| s.0 == Etat::Attente) { s.0 = Etat::Encours; } }
                Evt::Fini(m) => {
                    self.rx = None;
                    for e in &mut self.etapes { if e.0 == Etat::Encours { e.0 = Etat::Attente; } }
                    let v = m.verdict();
                    noter(match v.0 { Etat::Bon => Niveau::Ok, Etat::Moyen => Niveau::Attention, _ => Niveau::Erreur }, tr("Diagnostic", "Diagnosis"), &v.1);
                    self.resultat = Some(*m);
                }
            }
        }
    }
}

fn dessin(e: Etat) -> (&'static str, Color32) { match e { Etat::Bon => (ic::BIEN, vert()), Etat::Moyen => (ic::ATTENTION, orange()), Etat::Mauvais => (ic::CROIX, rouge()), _ => (ic::PLUS, encre(130)) } }

impl App {
    /// Lance le test avec ce que l'app sait déjà : la box, son état, et le signal Wi-Fi de ce PC.
    pub fn diagnostiquer(&mut self, ctx: &egui::Context) {
        let moi: Vec<String> = reseau::cartes().into_iter().map(|c| c.0.to_string()).collect();
        let signal = self.fiches.iter().filter(|f| f.connecte).filter_map(|f| f.etat.as_deref()).flat_map(|e| &e.clients).filter(|c| c.actif && moi.contains(&c.ip)).find_map(|c| c.signal);
        let dit = self.internet_n().map(|i| &self.fiches[i]).filter(|f| f.connecte).and_then(|f| f.etat.as_deref()).map(|e| e.info("Internet")).filter(|x| !x.is_empty()).map(|x| x == "Connecté");
        let ip = self.sortie_ip().and_then(|x| x.parse().ok());
        let c = ctx.clone();
        self.diagnostic.lancer(ip, signal, dit, move || c.request_repaint());
    }

    pub fn carte_diagnostic(&mut self, ui: &mut egui::Ui) {
        let mut lancer = false;
        groupe(ui, tr("Internet marche mal ?", "Internet trouble?"), |ui| carte(ui, |ui| {
            let d = &self.diagnostic;
            ui.horizontal(|ui| {
                let (i, c, t, s) = match &d.resultat {
                    Some(m) => { let (e, t, s) = m.verdict(); let (i, c) = dessin(e); (i, c, t, s) }
                    None if d.encours() => (ic::ANALYSE, accent(), tr("Test en cours…", "Testing…").into(), String::new()),
                    None => (ic::ANALYSE, accent(), tr("Trouver d'où vient le problème", "Find where the problem is").into(), tr("Teste ce PC, sa liaison, la box, Internet puis le DNS, en quelques secondes. Rien n'est modifié.", "Tests this PC, its link, the router, the Internet, then DNS, in a few seconds. Nothing is changed.").into()),
                };
                medaillon(ui, i, c, 44.0);
                ui.add_space(6.0);
                let place = (ui.available_width() - 130.0).max(200.0);
                ui.allocate_ui_with_layout(egui::vec2(place, 44.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.set_width(place);
                    ui.spacing_mut().item_spacing.y = 3.0;
                    ui.add(egui::Label::new(titre(t)).wrap());
                    if !s.is_empty() { ui.add(egui::Label::new(RichText::new(s).weak()).wrap()); }
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if d.encours() { ui.spinner(); } else { lancer = ui.add(principal(if d.resultat.is_some() { tr("Retester", "Test again") } else { tr("Tester", "Test") })).clicked(); }
                });
            });
            if d.etapes.is_empty() { return; }
            ui.add_space(2.0);
            let noms = [tr("Ce PC", "This PC"), tr("Wi-Fi ou câble", "Wi-Fi or cable"), tr("La box", "The router"), "Internet", tr("DNS (noms de sites)", "DNS (site names)")];
            for (n, (e, t)) in noms.iter().zip(&d.etapes) {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(egui::vec2(20.0, 20.0), egui::Sense::hover());
                    if *e == Etat::Encours { ui.put(r.shrink(3.0), egui::Spinner::new().size(14.0)); }
                    else { let (i, c) = dessin(*e); ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, i, egui::FontId::new(14.0, icones()), c); }
                    ui.allocate_ui_with_layout(egui::vec2(170.0, 20.0), egui::Layout::left_to_right(egui::Align::Center), |ui| { ui.set_min_width(170.0); ui.label(*n); });
                    ui.label(RichText::new(if *e == Etat::Attente && !d.encours() { tr("Pas testé : l'étape d'avant a échoué", "Not tested: the previous step failed") } else { t }).weak());
                });
            }
        }));
        if lancer { let c = ui.ctx().clone(); self.diagnostiquer(&c); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn bon() -> Mesures { Mesures { box_: Some(Ipv4Addr::new(10, 0, 0, 1)), lien: Some((true, 866)), signal: Some(-50), vers_box: Pings { envoyes: 10, recus: 10, ms: 2 }, box_repond: true, vers_internet: Pings { envoyes: 10, recus: 10, ms: 12 }, internet: true, dns: true, box_dit: Some(true) } }
    fn dit(m: Mesures, mot: &str, e: Etat) { let v = m.verdict(); assert!(v.0 == e && v.1.contains(mot), "{v:?}"); }

    #[test]
    fn d_ou_vient_le_probleme() {
        dit(bon(), "Tout répond", Etat::Bon);
        dit(Mesures { box_: None, internet: false, box_repond: false, ..bon() }, "aucune box", Etat::Mauvais);
        let muette = Mesures { box_repond: false, internet: false, dns: false, vers_box: Pings { envoyes: 10, ..Default::default() }, ..bon() };
        dit(muette.clone(), "en Wi-Fi", Etat::Mauvais);
        dit(Mesures { lien: Some((false, 1000)), ..muette }, "par le câble", Etat::Mauvais);
        dit(Mesures { internet: false, dns: false, ..bon() }, "Internet est coupé", Etat::Mauvais);
        dit(Mesures { dns: false, ..bon() }, "DNS", Etat::Mauvais);
        dit(Mesures { signal: Some(-82), ..bon() }, "Wi-Fi entre ce PC", Etat::Moyen);
        dit(Mesures { vers_internet: Pings { envoyes: 10, recus: 6, ms: 20 }, ..bon() }, "instable", Etat::Moyen);
        dit(Mesures { lien: Some((false, 100)), signal: None, ..bon() }, "100 Mb/s", Etat::Moyen);
        // Une box ou un réseau qui filtre le ping n'est pas une panne.
        dit(Mesures { box_repond: false, vers_box: Pings { envoyes: 10, ..Default::default() }, vers_internet: Pings { envoyes: 10, ..Default::default() }, ..bon() }, "Tout répond", Etat::Bon);
    }
}
