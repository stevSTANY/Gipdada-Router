//! Bilan de sécurité : une note sur 20, et de quoi corriger chaque point.
use super::*;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Gravite { Bien, Leger, Moyen, Grave }
impl Gravite { fn points(self) -> u32 { match self { Gravite::Bien => 0, Gravite::Leger => 1, Gravite::Moyen => 3, Gravite::Grave => 7 } } }

#[derive(Debug)]
enum Remede { Voir(Onglet), /** (action, question) */ Agir(Action, String) }
#[derive(Debug)]
struct Constat { g: Gravite, ic: &'static str, nom: String, aide: String, remede: Option<Remede> }

/// Un mot de passe Wi-Fi se teste hors ligne, à des milliards d'essais : la longueur compte avant tout. 0 = absent, 1 = faible, 2 = bon.
fn force(cle: &str) -> u8 {
    let n = cle.chars().count();
    if n == 0 { return 0; }
    let genres = [cle.chars().any(|c| c.is_ascii_digit()), cle.chars().any(|c| c.is_lowercase()), cle.chars().any(|c| c.is_uppercase()), cle.chars().any(|c| !c.is_alphanumeric())].iter().filter(|x| **x).count();
    let varies = { let mut l: Vec<char> = cle.chars().collect(); l.sort_unstable(); l.dedup(); l.len() };
    if varies < 5 || n < 12 || genres == 1 && n < 16 { 1 } else { 2 }
}

/// Port qui donne la main sur un appareil, et qu'on ne laisse jamais ouvert à tout Internet.
fn port_risque(p: &str) -> Option<&'static str> {
    let (a, b) = match p.split_once(['-', ':']) { Some((a, b)) => (a.trim().parse::<u16>().ok()?, b.trim().parse::<u16>().ok()?), None => { let n = p.trim().parse().ok()?; (n, n) } };
    [(23, "Telnet"), (445, tr("partage de fichiers Windows", "Windows file sharing")), (139, tr("partage de fichiers Windows", "Windows file sharing")), (3389, tr("bureau à distance", "remote desktop")), (5900, "VNC"), (21, "FTP"), (22, "SSH")].into_iter().find(|x| (a..=b).contains(&x.0)).map(|x| x.1)
}

/// `box_` : c'est elle qui protège la maison d'Internet. Un point que le routeur ne donne pas n'est pas compté.
fn examiner(e: &Etat, k: &Capacites, box_: bool) -> Vec<Constat> {
    let mut l = vec![];
    let mut dire = |g, ic, nom: String, aide: &str, remede| l.push(Constat { g, ic, nom, aide: aide.into(), remede });
    let mut vus: Vec<(&str, Option<&str>)> = vec![];
    for r in e.radios.iter().filter(|r| r.active && !r.ssid.is_empty()) {
        let cle = r.cle.as_ref().map(|c| c.0.as_str());
        if vus.contains(&(&r.ssid, cle)) { continue; }
        vus.push((&r.ssid, cle));
        let voir = || Some(Remede::Voir(Onglet::Wifi));
        match cle.map(force) {
            Some(0) => dire(Gravite::Grave, ic::WIFI, f!("Le Wi-Fi « {} » n'a pas de mot de passe" => "The Wi-Fi \"{}\" has no password", r.ssid), tr("N'importe qui à portée peut s'y connecter et voir tes appareils.", "Anyone within range can join and see your devices."), voir()),
            Some(1) => dire(Gravite::Moyen, ic::WIFI, f!("Le mot de passe du Wi-Fi « {} » est trop simple" => "The password of the Wi-Fi \"{}\" is too simple", r.ssid), tr("12 caractères au moins, avec des lettres et des chiffres, ou plusieurs mots à la suite.", "At least 12 characters, with letters and digits, or several words in a row."), voir()),
            Some(_) => dire(Gravite::Bien, ic::WIFI, f!("Mot de passe du Wi-Fi « {} » solide" => "Strong password on the Wi-Fi \"{}\"", r.ssid), "", None),
            None => {}
        }
    }
    let (mut anciens, mut surs) = (vec![], false);
    for r in e.reglages.iter().filter(|r| r.id.starts_with("chiffrement")) { if let Valeur::Choix(v, _) = &r.valeur {
        if matches!(v.as_str(), "none" | "None" | "psk" | "psk-mixed" | "WPA-Personal" | "WPA-WPA2-Personal") || v.to_lowercase().contains("wep") { let n = accueil::bande(&champ(&r.sur)); if !anciens.contains(&n) { anciens.push(n); } } else { surs = true; }
    } }
    if !anciens.is_empty() { dire(Gravite::Moyen, ic::CADENAS, f!("Sécurité du Wi-Fi dépassée ({})" => "Outdated Wi-Fi security ({})", anciens.join(", ")), tr("Le WPA et le WEP se cassent. Choisis WPA2, ou WPA2 et WPA3.", "WPA and WEP can be broken. Choose WPA2, or WPA2 and WPA3."), Some(Remede::Voir(Onglet::Wifi))); }
    else if surs { dire(Gravite::Bien, ic::CADENAS, tr("Sécurité du Wi-Fi à jour (WPA2 ou WPA3)", "Up-to-date Wi-Fi security (WPA2 or WPA3)").into(), "", None); }
    if let Some(m) = e.maj.as_ref().filter(|m| !m.nouvelle.is_empty()) { dire(Gravite::Moyen, ic::MAJ, f!("Mise à jour {} disponible" => "Update {} available", m.nouvelle), tr("Les mises à jour corrigent des failles connues.", "Updates fix known security holes."), Some(Remede::Voir(Onglet::Systeme))); }
    if !box_ { return l; }
    if let Some(p) = &e.parefeu {
        for (v6, n, niveau) in [(false, "IPv4", &p.niveau4), (true, "IPv6", &p.niveau6)] {
            if !k.niveaux || niveau.is_empty() { continue; }
            if niveau == "Low" { dire(Gravite::Grave, ic::BOUCLIER, f!("Le pare-feu {n} est au niveau faible" => "The {n} firewall is set to low"), tr("Le niveau moyen convient à presque toutes les maisons.", "The medium level suits almost every home."), Some(Remede::Agir(Action::Parefeu(v6, "Medium".into()), f!("Passer le pare-feu {n} au niveau moyen ?" => "Set the {n} firewall to medium?")))); }
            else { dire(Gravite::Bien, ic::BOUCLIER, f!("Pare-feu {n} actif" => "{n} firewall on"), "", None); }
        }
        if k.dmz { match &p.dmz { Some(ip) => dire(Gravite::Grave, ic::BOUCLIER, f!("{ip} est entièrement exposé à Internet" => "{ip} is fully exposed to the Internet"), tr("La DMZ ouvre tous ses ports. Une redirection de port suffit presque toujours.", "The DMZ opens all its ports. A port forward is almost always enough."), Some(Remede::Agir(Action::Dmz(None), tr("Supprimer la DMZ ?", "Delete the DMZ?").into()))), None => dire(Gravite::Bien, ic::BOUCLIER, tr("Aucun appareil exposé (DMZ)", "No exposed device (DMZ)").into(), "", None) } }
        if k.upnp && !p.sans_upnp {
            if p.upnp { dire(Gravite::Moyen, ic::APPAREILS, tr("L'UPnP est allumé", "UPnP is on").into(), tr("Un logiciel ou un objet piraté peut ouvrir un port sans te demander. Les consoles de jeu s'en servent : garde-le si tu joues en ligne.", "A hacked program or gadget can open a port without asking you. Game consoles use it: keep it if you play online."),
                Some(Remede::Agir(Action::Upnp(false), tr("Désactiver l'UPnP ? Les consoles, caméras et accès à distance peuvent ne plus marcher depuis l'extérieur.", "Disable UPnP? Consoles, cameras and remote access may stop working from outside.").into()))); }
            else { dire(Gravite::Bien, ic::APPAREILS, tr("UPnP éteint", "UPnP off").into(), "", None); }
        }
        if k.ping && (p.ping4 || k.niveaux && p.ping6) { dire(Gravite::Leger, ic::MONDE, tr("La box répond au ping depuis Internet", "The router answers pings from the Internet").into(), tr("Elle se remarque plus facilement. Sans danger en soi.", "It is easier to notice. Harmless in itself."), Some(Remede::Agir(Action::Ping(false, false), tr("Ne plus répondre au ping depuis Internet ?", "Stop answering pings from the Internet?").into()))); }
    }
    if let Some(r) = e.reglages.iter().find(|r| r.id == "acces_distant") {
        if r.valeur == Valeur::Oui(true) { dire(Gravite::Grave, ic::MONDE, tr("La page de réglage de la box est ouverte depuis Internet", "The router's settings page is open from the Internet").into(), tr("Il suffit de deviner le mot de passe pour prendre la main.", "Guessing the password is enough to take control."),
            Some(Remede::Agir(Action::Regler(r.id.clone(), Valeur::Oui(false)), tr("Fermer l'accès à distance ? La box ne sera plus réglable que depuis la maison.", "Close remote access? The router can then only be set up from home.").into()))); }
        else { dire(Gravite::Bien, ic::MONDE, tr("Page de réglage fermée à Internet", "Settings page closed to the Internet").into(), "", None); }
    }
    if k.ports {
        let ouverts: Vec<(&str, &str)> = e.regles.iter().filter(|r| r.active).map(|r| (r.port_ext.as_str(), r.dest.as_str())).chain(e.ouvertures.iter().flatten().filter(|o| o.active).map(|o| (o.port.as_str(), o.ip.as_str()))).collect();
        let risques: Vec<(String, &str)> = ouverts.iter().filter_map(|(p, _)| Some((p.to_string(), port_risque(p)?))).collect();
        let voir = || Some(Remede::Voir(Onglet::Ports));
        for (p, quoi) in &risques { dire(Gravite::Grave, ic::MONDE, f!("Port {p} ouvert : {quoi}" => "Port {p} open: {quoi}"), tr("Ce port est attaqué en permanence sur Internet. Ferme-le, ou passe par un VPN.", "This port is under constant attack on the Internet. Close it, or use a VPN."), voir()); }
        let n = ouverts.len() - risques.len();
        if n > 0 { dire(Gravite::Leger, ic::MONDE, f!("{n} port{} ouvert{} depuis Internet" => "{n} port{}{} open from the Internet", if n > 1 { "s" } else { "" }, if n > 1 && !langue::anglais() { "s" } else { "" }), tr("Normal si tu t'en sers. Ferme ceux que tu ne reconnais pas.", "Fine if you use them. Close those you do not recognise."), voir()); }
        else if ouverts.is_empty() { dire(Gravite::Bien, ic::MONDE, tr("Aucun port ouvert depuis Internet", "No port open from the Internet").into(), "", None); }
    }
    l
}

/// Note sur 20. Plusieurs petits points ne font pas tomber à zéro ; un point grave ne laisse jamais mieux que 13.
fn note(l: &[&Constat]) -> u32 { 20u32.saturating_sub(l.iter().map(|c| c.g.points()).sum()) }

impl App {
    pub fn page_securite(&mut self, ui: &mut egui::Ui) {
        ui.heading(tr("Sécurité", "Security"));
        ui.add_space(4.0);
        let boite = self.internet_n().or_else(|| self.boite_n());
        // Un routeur jamais lu ne dit rien : son bilan serait faussement bon.
        let l: Vec<(usize, Vec<Constat>)> = self.fiches.iter().enumerate().filter(|(_, f)| f.lu.is_some() || f.ancien).filter_map(|(i, f)| { let c = examiner(f.etat.as_deref()?, &f.capacites(), Some(i) == boite); (!c.is_empty()).then_some((i, c)) }).collect();
        let tous: Vec<&Constat> = l.iter().flat_map(|x| &x.1).collect();
        if tous.is_empty() { carte(ui, |ui| ui.label(tr("Connecte d'abord ta box : le bilan se fait avec ce qu'elle dit.", "Sign in to your router first: the report is based on what it says."))); return; }
        let (n, a_voir) = (note(&tous), tous.iter().filter(|c| c.g != Gravite::Bien).count());
        let grave = tous.iter().any(|c| c.g == Gravite::Grave);
        let (mut vers, mut agir) = (None, None);
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            carte(ui, |ui| ui.horizontal(|ui| {
                let c = if grave || n < 10 { rouge() } else if n < 16 { orange() } else { vert() };
                medaillon(ui, ic::BOUCLIER, c, 52.0);
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    ui.label(RichText::new(format!("{n} / 20")).font(egui::FontId::new(24.0, gras())));
                    ui.label(RichText::new(if a_voir == 0 { tr("Rien à corriger sur ce que l'app sait lire.", "Nothing to fix in what the app can read.").into() } else { f!("{a_voir} point{} à regarder. Rien n'est changé sans ton accord." => "{a_voir} point{} to look at. Nothing is changed without your approval.", if a_voir > 1 { "s" } else { "" }) }).weak());
                });
            }));
            for (i, l) in &l {
                let f = &self.fiches[*i];
                let libre = f.libre();
                let mut l: Vec<&Constat> = l.iter().collect();
                l.sort_by_key(|c| std::cmp::Reverse(c.g.points()));
                groupe(ui, &f.c.nom, |ui| for (n, c) in l.into_iter().enumerate() {
                    let (i_, couleur) = match c.g { Gravite::Bien => (ic::BIEN, vert()), Gravite::Leger => (c.ic, accent()), Gravite::Moyen => (c.ic, orange()), Gravite::Grave => (ic::ATTENTION, rouge()) };
                    ui.push_id((i, n), |ui| rangee_coloree(ui, i_, couleur, &c.nom, &c.aide, |ui| match &c.remede {
                        Some(Remede::Voir(o)) => if ui.button(tr("Voir", "View")).clicked() { vers = Some(Page::Routeur(f.c.id.clone(), *o)); },
                        Some(Remede::Agir(a, q)) => if action(ui, libre, tr("Corriger…", "Fix…")).clicked() { agir = Some((*i, a.clone(), q.clone())); },
                        None => {}
                    }));
                });
            }
            ui.add_space(4.0);
            ui.label(RichText::new(tr("Le bilan ne voit que les réglages de tes routeurs : ni les mots de passe de tes comptes, ni les virus d'un appareil.", "The report only sees your routers' settings: neither your account passwords nor viruses on a device.")).small().weak());
            ui.add_space(10.0);
        });
        if let Some((i, a, q)) = agir { self.demander(a, q); if let Some(d) = &mut self.demande { d.fiche = i; } }
        if let Some(p) = vers { self.en_carte = false; self.aller(p); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mots_de_passe() {
        assert_eq!(["", "12345678", "motdepasse", "aaaaaaaaaaaaaaaaaaaa", "123456789012345", "Abcd1234Efgh", "cheval-pile-agrafe", "K7xQ2mZp9LrT4vBn"].map(force), [0, 1, 1, 1, 1, 2, 2, 2]);
    }

    #[test]
    fn ports_a_risque() {
        assert!(["22", "3389", "5000-6000", "20:25"].iter().all(|p| port_risque(p).is_some()));
        assert!(["443", "25565", "", "abc", "6000-7000"].iter().all(|p| port_risque(p).is_none()));
    }

    #[test]
    fn bilan() {
        let k = capacites("livebox", true);
        let radio = |cle: &str| Radio { ssid: "maison".into(), active: true, cle: Some(Secret(cle.into())), ..Default::default() };
        let mut e = Etat { radios: vec![radio("Abcd1234Efgh"), radio("Abcd1234Efgh")], parefeu: Some(Parefeu { niveau4: "Medium".into(), niveau6: "Medium".into(), ..Default::default() }), ..Default::default() };
        let n = |e: &Etat, b| { let l = examiner(e, &k, b); (note(&l.iter().collect::<Vec<_>>()), l.len()) };
        // Le même Wi-Fi sur deux bandes ne compte qu'une fois.
        assert_eq!((n(&e, true), n(&e, false)), ((20, 6), (20, 1)));
        let p = e.parefeu.as_mut().unwrap();
        (p.niveau4, p.upnp, p.dmz) = ("Low".into(), true, Some("192.168.1.9".into()));
        e.regles = vec![Regle { port_ext: "443".into(), active: true, ..Default::default() }, Regle { port_ext: "23".into(), active: false, ..Default::default() }];
        assert_eq!(n(&e, true).0, 20 - 7 - 7 - 3 - 1);
        // Une clé pas lue ne fait ni monter ni descendre la note.
        e.radios[0].cle = None; e.radios.truncate(1);
        assert_eq!(n(&e, false), (20, 0));
    }
}
