//! Recherche partout (Ctrl+K) : un nom, une adresse ou un réglage, et on y va.
use super::*;

#[derive(Clone)]
enum But { Page(Page), /** Fiche d'un appareil, vue depuis ce routeur. */ Appareil(Page, Box<Client>) }
#[derive(Clone)]
struct Choix { ic: &'static str, nom: String, suite: String, /** Autres mots qui le trouvent. */ mots: String, but: But }

#[derive(Default)]
pub struct Palette { ouverte: bool, neuve: bool, texte: String, place: usize }

/// Minuscules sans accents : « reglages » trouve « Réglages ».
pub fn simple(t: &str) -> String {
    t.trim().to_lowercase().chars().map(|c| match c { 'à' | 'â' | 'ä' => 'a', 'é' | 'è' | 'ê' | 'ë' => 'e', 'î' | 'ï' => 'i', 'ô' | 'ö' => 'o', 'ù' | 'û' | 'ü' => 'u', 'ç' => 'c', '’' => '\'', c => c }).collect()
}

/// Plus petit = mieux. Tous les mots tapés doivent y être.
fn note(q: &str, nom: &str, reste: &str) -> Option<u8> {
    let (n, r) = (simple(nom), simple(reste));
    if !q.split_whitespace().all(|m| n.contains(m) || r.contains(m)) { return None; }
    Some(if n == q { 0 } else if n.starts_with(q) { 1 } else if n.split([' ', '-', '(', '\'']).any(|m| m.starts_with(q)) { 2 } else if n.contains(q) { 3 } else { 4 })
}

const MAX: usize = 9;

impl App {
    pub fn palette_ouverte(&self) -> bool { self.palette.ouverte }
    pub fn fermer_palette(&mut self) { self.palette = Palette::default(); }
    pub fn ouvrir_palette(&mut self) { self.palette = Palette { ouverte: true, neuve: true, ..Default::default() }; }

    fn choix_partout(&self) -> Vec<Choix> {
        let c = |ic, nom: &str, suite: &str, mots: &str, p: Page| Choix { ic, nom: nom.into(), suite: suite.into(), mots: mots.into(), but: But::Page(p) };
        let app = tr("Page de l'app", "App page");
        let mut l = vec![
            c(ic::ACCUEIL, tr("Accueil", "Home"), app, "", Page::Accueil),
            c(ic::DECOUVERTE, tr("Découverte", "Discovery"), app, "ajouter routeur box add router", Page::Decouverte),
            c(ic::CARTE, tr("Cartographie", "Network map"), app, "carte map plan", Page::Carte),
            c(ic::MONDE, "Internet", tr("Diagnostic, test de débit, coupures, historique", "Diagnosis, speed test, outages, history"), "internet marche mal vitesse debit speed test coupures panne historique courbes fibre ping dns", Page::Internet),
            c(ic::GROUPE, tr("Groupes", "Groups"), app, "enfants consoles couper internet kids reveiller wake on lan wol", Page::Groupes),
            c(ic::BOUCLIER, tr("Sécurité", "Security"), tr("Bilan et corrections", "Report and fixes"), "bilan note risque score", Page::Securite),
            c(ic::JOURNAL, tr("Journal", "Log"), app, "erreurs errors", Page::Journal),
            c(ic::ANALYSE, tr("Analyser", "Scan"), app, "nmap ports", Page::Analyse),
            c(ic::REGLAGES, tr("Paramètres", "Settings"), app, "", Page::Reglages),
        ];
        let p = tr("Paramètres", "Settings");
        for (ic, n, m) in [(ic::LANGUE, tr("Langue", "Language"), "anglais francais english french"), (ic::LUMIERE, tr("Thème", "Theme"), "sombre clair dark light"), (ic::COULEUR, tr("Fond de la fenêtre", "Window background"), "mica transparence"), (ic::ACTUALISER, tr("Actualisation automatique", "Automatic refresh"), "f5"), (ic::MAJ, tr("Mises à jour de l'application", "Application updates"), "version update"), (ic::DOSSIER, tr("Dossier de l'app", "App folder"), "donnees data")] { l.push(c(ic, n, p, m, Page::Reglages)); }
        for g in &self.groupes { l.push(c(ic::GROUPE, &g.nom, tr("Groupe d'appareils", "Device group"), "", Page::Groupes)); }
        for f in &self.fiches {
            let (id, nom, k) = (&f.c.id, f.c.nom.as_str(), f.capacites());
            let page = |o| Page::Routeur(id.clone(), o);
            l.push(Choix { ic: ic::ROUTEUR, nom: nom.into(), suite: f.c.ip.clone(), mots: "routeur box router".into(), but: But::Page(page(Onglet::Resume)) });
            let mut r = |oui: bool, i, n: &str, m: &str, o| if oui { l.push(c(i, n, nom, m, page(o))); };
            r(k.local, ic::APPAREILS, tr("Appareils", "Devices"), "liste clients list", Onglet::Appareils);
            r(k.local && !k.lecture, ic::WIFI, "Wi-Fi", "mot de passe cle nom canal reseau qr code password channel", Onglet::Wifi);
            r(k.canal, ic::WIFI, tr("Canal Wi-Fi", "Wi-Fi channel"), "", Onglet::Wifi);
            r(k.reseau, ic::CADENAS, tr("Nom et mot de passe du Wi-Fi", "Wi-Fi name and password"), "cle ssid key", Onglet::Wifi);
            r(k.voisins, ic::WIFI, tr("Réseaux Wi-Fi voisins", "Nearby Wi-Fi networks"), "canal encombre", Onglet::Wifi);
            r(k.ports, ic::MONDE, tr("Ports ouverts", "Open ports"), "ouvrir redirection nat forward", Onglet::Ports);
            r(k.parefeu, ic::BOUCLIER, tr("Pare-feu", "Firewall"), "regles niveau", Onglet::Parefeu);
            r(k.upnp, ic::BOUCLIER, "UPnP", "", Onglet::Parefeu);
            r(k.dmz, ic::BOUCLIER, "DMZ", "", Onglet::Parefeu);
            r(k.ping, ic::MONDE, tr("Répondre au ping", "Answer pings"), "", Onglet::Parefeu);
            r(k.dhcp, ic::ETIQUETTE, tr("Adresses IP réservées", "Reserved IP addresses"), "dhcp bail fixe plage", Onglet::Dhcp);
            if let Some(e) = &f.etat {
                r(e.invite.is_some(), ic::INVITE, tr("Wi-Fi invité", "Guest Wi-Fi"), "", Onglet::Wifi);
                r(e.horaires.is_some(), ic::HORLOGE, tr("Horaires du Wi-Fi", "Wi-Fi schedule"), "", Onglet::Wifi);
                r(e.telephone.is_some(), ic::TELEPHONE, tr("Téléphone", "Telephone"), "appels calls", Onglet::Telephone);
                r(e.maj.is_some(), ic::MAJ, tr("Mise à jour du routeur", "Router update"), "logiciel firmware", Onglet::Systeme);
                let mut deja = vec![];
                for x in &e.reglages { let t = reglages::fiche(&x.id); if !deja.contains(&t.nom) { deja.push(t.nom); r(true, ic::REGLAGES, t.nom.trim_end_matches('…'), "", t.page); } }
            }
        }
        let mut vus = std::collections::HashSet::new();
        for i in self.boite_n().into_iter().chain(0..self.fiches.len()) {
            let page = Page::Routeur(self.fiches[i].c.id.clone(), Onglet::Appareils);
            for c in self.clients_de(i) {
                if c.mac.is_empty() || !vus.insert(c.mac.clone()) { continue; }
                let etat = if c.actif { champ(&c.lien) } else { tr("hors ligne", "offline").into() };
                l.push(Choix { ic: ic::APPAREILS, nom: if c.nom.is_empty() { c.mac.clone() } else { c.nom.clone() }, suite: [c.ip.as_str(), &etat].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join("  ·  "), mots: format!("{} {} {}", c.mac, c.mac.replace(':', ""), c.detail("Fabricant")), but: But::Appareil(page.clone(), Box::new(c)) });
            }
        }
        l
    }

    pub fn palette(&mut self, ctx: &egui::Context) {
        let autre = self.demande.is_some() || self.detail.is_some() || self.renommer.is_some() || self.retrait.is_some() || self.avance.ouverte() || self.groupe.is_some();
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::K)) { if self.palette.ouverte { self.fermer_palette(); } else if !autre { self.ouvrir_palette(); } }
        if !self.palette.ouverte { return; }
        let q = simple(&self.palette.texte);
        let mut l: Vec<(u8, Choix)> = self.choix_partout().into_iter().filter_map(|c| Some((if q.is_empty() { 0 } else { note(&q, &c.nom, &format!("{} {}", c.suite, c.mots))? }, c))).collect();
        l.sort_by_key(|x| x.0);
        l.truncate(MAX);
        let (haut, bas, entree) = ctx.input_mut(|i| (i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp), i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown), i.key_pressed(egui::Key::Enter)));
        let p = &mut self.palette;
        if bas { p.place += 1; } else if haut { p.place = p.place.saturating_sub(1); }
        p.place = p.place.min(l.len().saturating_sub(1));
        let mut va = entree.then_some(p.place);
        let m = dialogue("recherche partout", ctx).show(ctx, |ui| {
            ui.set_width(520.0);
            let champ = ui.add(champ_texte(&mut p.texte).hint_text(tr("Un nom, une adresse, un réglage…", "A name, an address, a setting…")).desired_width(520.0));
            if std::mem::take(&mut p.neuve) || !champ.has_focus() { champ.request_focus(); }
            if champ.changed() { p.place = 0; }
            // Hauteur fixe : la fenêtre ne saute pas pendant qu'on tape.
            ui.allocate_ui_with_layout(egui::vec2(520.0, MAX as f32 * 42.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.set_min_size(egui::vec2(520.0, MAX as f32 * 42.0));
                ui.spacing_mut().item_spacing.y = 2.0;
                if l.is_empty() { ui.add_space(12.0); ui.label(RichText::new(tr("Rien trouvé.", "Nothing found.")).weak()); }
                for (n, (_, c)) in l.iter().enumerate() {
                    let (r, rep) = ui.allocate_exact_size(egui::vec2(520.0, 40.0), egui::Sense::click());
                    if rep.hovered() && ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO) { p.place = n; }
                    if n == p.place { ui.painter().rect_filled(r, 5, voile(22)); ui.painter().rect_filled(egui::Rect::from_center_size(egui::pos2(r.left() + 1.5, r.center().y), egui::vec2(3.0, 18.0)), 2, accent()); }
                    let t = ui.painter().with_clip_rect(r.shrink2(egui::vec2(8.0, 0.0)));
                    t.text(egui::pos2(r.left() + 24.0, r.center().y), egui::Align2::CENTER_CENTER, c.ic, egui::FontId::new(16.0, icones()), accent());
                    t.text(egui::pos2(r.left() + 48.0, r.center().y - 8.0), egui::Align2::LEFT_CENTER, &c.nom, egui::FontId::proportional(14.0), encre(250));
                    t.text(egui::pos2(r.left() + 48.0, r.center().y + 10.0), egui::Align2::LEFT_CENTER, &c.suite, egui::FontId::proportional(12.0), encre(165));
                    if rep.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { va = Some(n); }
                }
            });
            ui.label(RichText::new(tr("↑ ↓ pour choisir, Entrée pour ouvrir, Échap pour fermer", "↑ ↓ to choose, Enter to open, Esc to close")).small().weak());
        });
        if let Some((_, c)) = va.and_then(|n| l.into_iter().nth(n)) {
            self.fermer_palette();
            match c.but {
                But::Page(p) => { if matches!(p, Page::Routeur(_, Onglet::Appareils)) { self.en_carte = false; } self.aller(p); }
                But::Appareil(p, c) => { self.aller(p); (self.en_carte, self.montres, self.contour, self.viser) = (false, vec![c.mac.clone()], true, true); let ip = c.ip.clone(); self.detail = Some((*c, ip)); }
            }
        } else if m.should_close() { self.fermer_palette(); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn trouve_sans_accents_et_dans_l_ordre() {
        assert_eq!(note("parametres", "Paramètres", ""), Some(0));
        assert_eq!(note("para", "Paramètres", ""), Some(1));
        assert_eq!(note("canal", "Changer le canal", ""), Some(2));
        assert_eq!(note("10.0.0.2", "Télé", "10.0.0.25 Câble"), Some(4));
        assert_eq!(note("tele cable", "Télé", "10.0.0.25 Câble"), Some(4));
        assert_eq!(note("imprimante", "Télé", "10.0.0.25"), None);
    }
}
