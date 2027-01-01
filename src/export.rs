//! Exports dans Téléchargements : tableaux pour Excel, et carte du réseau en image.
use super::*;
use eframe::{egui_glow, glow::{self, HasContext}};

/// Chemin libre dans Téléchargements (ailleurs pendant les essais), avec la date dans le nom.
fn chemin(nom: &str, ext: &str) -> Res<PathBuf> {
    let d = std::env::var_os("RESEAU_DOSSIER").map(PathBuf::from).or_else(telechargements).ok_or(tr("dossier Téléchargements introuvable", "Downloads folder not found"))?;
    let propre: String = nom.chars().map(|c| if c.is_control() || r#"\/:*?"<>|"#.contains(c) { '-' } else { c }).collect();
    let date = historique::date(historique::maintenant()).replace('/', "-").replace(':', "h");
    Ok(d.join(format!("{} ({date}).{ext}", propre.trim())))
}

/// Une case. Un nom d'appareil vient du réseau : commencé par « = », Excel le prendrait pour une formule.
fn case(t: &str, sep: char) -> String {
    let nombre = t.parse::<f64>().is_ok();
    let t = if !nombre && t.starts_with(['=', '+', '-', '@', '\t', '\r']) { format!("'{t}") } else { t.into() };
    if t.contains([sep, '"', '\n', '\r']) { format!("\"{}\"", t.replace('"', "\"\"")) } else { t }
}

fn texte_csv(l: &[Vec<String>], sep: char) -> String { l.iter().map(|l| l.iter().map(|c| case(c, sep)).collect::<Vec<_>>().join(&sep.to_string()) + "\r\n").collect() }

/// Le séparateur est celui réglé dans Windows : sans lui, Excel met tout dans une seule colonne.
pub fn csv(nom: &str, l: &[Vec<String>]) -> Res<PathBuf> {
    let sep = registre(false, r"Control Panel\International", "sList").and_then(|s| s.chars().next()).unwrap_or(';');
    let f = chemin(nom, "csv")?;
    // La marque du début dit à Excel que les accents sont en UTF-8.
    std::fs::write(&f, format!("\u{feff}{}", texte_csv(l, sep))).map_err(|e| e.to_string())?;
    Ok(f)
}

const LARGE: f32 = 1400.0;
const MARGE: f32 = 24.0;

/// Carte entière, même ce qui dépasse de la fenêtre : dessinée à part, dans une image au fond uni.
pub fn carte_png(gl: &Arc<glow::Context>, vue: &vues::Carte) -> Res<PathBuf> {
    let ctx = egui::Context::default();
    installer(&ctx);
    appliquer(&ctx, clair());
    let fond = if clair() { Color32::from_gray(243) } else { Color32::from_gray(32) };
    let mut peintre = egui_glow::Painter::new(gl.clone(), "", None, false).map_err(|e| e.to_string())?;
    let cote = peintre.max_texture_side();
    let image = |haut: f32, zoom: f32, bas: &mut f32| {
        let mut i = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(LARGE, haut))), max_texture_side: Some(cote), ..Default::default() };
        i.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(zoom);
        ctx.run_ui(i, |ui| { egui::Frame::new().fill(fond).inner_margin(MARGE).show(ui, |ui| { carte::dessiner(ui, &vue.noeuds, ""); *bas = ui.min_rect().bottom(); }); })
    };
    // Deux images pour connaître la hauteur et charger les logos, puis la bonne. Une très longue carte sort moins fine, jamais coupée.
    let (mut bas, mut zoom) = (0.0, 2.0);
    let (mut sorties, mut haut) = (vec![], 20_000.0);
    for _ in 0..4 {
        sorties.push(image(haut, zoom, &mut bas));
        haut = (bas + MARGE).ceil();
        zoom = (cote as f32 / haut).min(2.0);
    }
    let taille = [(LARGE * zoom) as u32, (haut * zoom) as u32];
    let mut o = sorties.pop().ok_or("image")?;
    for mut s in sorties { for (id, l) in &s.textures_delta.set { for d in l { peintre.set_texture(*id, d); } } s.textures_delta.clear(); }
    let formes = ctx.tessellate(o.shapes, o.pixels_per_point);
    let pixels = unsafe {
        let (toile, texture) = (gl.create_framebuffer()?, gl.create_texture()?);
        gl.bind_texture(glow::TEXTURE_2D, Some(texture));
        gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, taille[0] as i32, taille[1] as i32, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(None));
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(toile));
        gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(texture), 0);
        let pret = gl.check_framebuffer_status(glow::FRAMEBUFFER) == glow::FRAMEBUFFER_COMPLETE;
        let mut p = vec![0u8; (taille[0] * taille[1] * 4) as usize];
        if pret {
            peintre.clear(taille, fond.to_normalized_gamma_f32());
            peintre.paint_and_update_textures(taille, o.pixels_per_point, &formes, &mut o.textures_delta);
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(toile));
            gl.read_pixels(0, 0, taille[0] as i32, taille[1] as i32, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelPackData::Slice(Some(&mut p)));
        }
        gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        gl.delete_framebuffer(toile);
        gl.delete_texture(texture);
        pret.then_some(p)
    };
    peintre.destroy();
    let pixels = pixels.ok_or(tr("la carte graphique refuse cette taille d'image", "the graphics card refuses this image size"))?;
    let f = chemin(tr("Carte du réseau", "Network map"), "png")?;
    // OpenGL range les lignes de bas en haut.
    let ligne = taille[0] as usize * 4;
    let rvb: Vec<u8> = pixels.chunks_exact(ligne).rev().flat_map(|l| l.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]])).collect();
    let mut e = png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(&f).map_err(|e| e.to_string())?), taille[0], taille[1]);
    e.set_color(png::ColorType::Rgb);
    e.write_header().and_then(|mut w| w.write_image_data(&rvb)).map_err(|e| e.to_string())?;
    Ok(f)
}

impl App {
    /// Menu « Exporter » de la liste et de la carte.
    pub fn menu_exporter(&mut self, ui: &mut egui::Ui) {
        menu(ui, tr("Exporter", "Export"), |ui| {
            if ui.button(tr("Liste pour Excel (.csv)", "List for Excel (.csv)")).clicked() { self.telecharge = Some(csv(tr("Appareils", "Devices"), &self.table_appareils())); ui.close(); }
            if ui.button(tr("Carte en image (.png)", "Map as an image (.png)")).clicked() {
                if self.page != Page::Carte { self.en_carte = true; }
                self.image_voulue = true;
                ui.close();
            }
        });
    }

    /// Tous les appareils de la page : ceux du routeur affiché, ou de toute la maison sur la cartographie.
    fn table_appareils(&self) -> Vec<Vec<String>> {
        let ordre: Vec<usize> = match self.choisi() { Some(i) => vec![i], None => self.boite_n().into_iter().chain(0..self.fiches.len()).collect() };
        let q = self.filtre.trim().to_lowercase();
        let mut vus = std::collections::HashSet::new();
        let mut l: Vec<Client> = ordre.into_iter().flat_map(|i| self.clients_de(i)).filter(|c| (c.actif || self.hors_ligne) && vus.insert(c.mac.clone()) && (q.is_empty() || format!("{} {} {}", c.nom, c.ip, c.mac).to_lowercase().contains(&q))).collect();
        l.sort_by_key(|c| c.ip.parse::<std::net::Ipv4Addr>().map_or(u32::MAX, u32::from));
        self.table(&l)
    }

    pub fn table(&self, l: &[Client]) -> Vec<Vec<String>> {
        let oui = |b| if b { tr("oui", "yes") } else { tr("non", "no") }.to_string();
        std::iter::once([tr("Nom", "Name"), tr("Adresse IP", "IP address"), tr("Adresse MAC", "MAC address"), tr("Liaison", "Link"), "Signal (dBm)", tr("Connecté", "Connected"), tr("Bloqué", "Blocked"), tr("Groupes", "Groups"), tr("Fabricant", "Manufacturer")].map(String::from).to_vec())
            .chain(l.iter().map(|c| vec![c.nom.clone(), c.ip.clone(), c.mac.clone(), champ(&c.lien), c.signal.map_or(String::new(), |s| s.to_string()), oui(c.actif), oui(c.bloque),
                self.groupes.iter().filter(|g| g.macs.contains(&c.mac)).map(|g| g.nom.as_str()).collect::<Vec<_>>().join(", "), c.detail("Fabricant").into()])).collect()
    }

    /// Dernier fichier enregistré depuis cette page, ou l'erreur.
    pub fn fichier_enregistre(&self, ui: &mut egui::Ui) {
        match &self.telecharge {
            Some(Ok(f)) => { ui.horizontal(|ui| {
                ui.label(RichText::new(tr("Enregistré :", "Saved:")).color(vert()));
                if ui.button(tr("Ouvrir", "Open")).clicked() { let _ = std::process::Command::new("explorer").arg(f).spawn(); }
                if ui.button(tr("Voir dans le dossier", "Show in folder")).clicked() {
                    use std::os::windows::process::CommandExt;
                    let _ = std::process::Command::new("explorer").raw_arg(format!("/select,\"{}\"", f.display())).spawn();
                }
                ui.add(egui::Label::new(f.display().to_string()).truncate());
            }); }
            Some(Err(x)) => { ui.label(RichText::new(f!("Pas de fichier : {x}" => "No file: {x}")).color(orange())); }
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cases_pour_excel() {
        let l = [vec!["a;b".to_string(), "dit \"x\"".into(), "=CMD()".into(), "-72".into(), "@home".into()]];
        assert_eq!(texte_csv(&l, ';'), "\"a;b\";\"dit \"\"x\"\"\";'=CMD();-72;'@home\r\n");
        assert_eq!(case("a;b", ','), "a;b");
    }
}
