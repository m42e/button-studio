use crate::{
    appearance::ImageFit,
    model::{BackgroundStyle, Design, Element, ElementKind, ImageAsset},
    render::{
        A4_HEIGHT_MM, A4_WIDTH_MM, PdfExportSummary, image_crop_uv, pdf_sheet_layout,
        render_project_preview_png,
    },
    svg_import::{parse_svg, svg_options},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use pdf_writer::{Content, Finish, Name, Pdf, Rect, Ref};
use std::{
    collections::{HashMap, hash_map::Entry},
    fmt::Write,
    fs,
    path::Path,
};

const POINTS_PER_MM: f32 = 72.0 / 25.4;
const RASTER_DPI: f32 = 600.0;

pub fn export_pdf_sheet(design: &Design, path: &Path) -> Result<usize, String> {
    let layout = sheet_layout(design)?;
    let mut sheet = PrintSheet::new();
    let badge = sheet.add_badge(design)?;
    sheet.add_page(layout.iter().map(|position| (*position, badge)));
    sheet.save(path)?;
    Ok(layout.len())
}

pub fn export_pdf_series(
    design: &Design,
    rows: &[HashMap<String, String>],
    path: &Path,
) -> Result<PdfExportSummary, String> {
    if rows.is_empty() {
        return Err("Import at least one CSV entry before exporting a series".into());
    }
    let layout = sheet_layout(design)?;
    let mut sheet = PrintSheet::new();
    // Copies and rows with the same visible content share one embedded badge.
    let mut badges = HashMap::new();
    for page_rows in rows.chunks(layout.len()) {
        let placements = page_rows
            .iter()
            .zip(&layout)
            .map(|(values, position)| {
                let personalized = design.personalized(values);
                let content = personalized
                    .elements
                    .iter()
                    .filter_map(|element| match &element.kind {
                        ElementKind::Text { text, .. } => Some(text.clone()),
                        ElementKind::QrCode { content, .. } => Some(content.clone()),
                        _ => None,
                    })
                    .collect::<Vec<_>>();
                let badge = match badges.entry(content) {
                    Entry::Occupied(entry) => *entry.get(),
                    Entry::Vacant(entry) => *entry.insert(sheet.add_badge(&personalized)?),
                };
                Ok((*position, badge))
            })
            .collect::<Result<Vec<_>, String>>()?;
        sheet.add_page(placements);
    }
    let pages = sheet.pages.len();
    sheet.save(path)?;
    Ok(PdfExportSummary {
        buttons: rows.len(),
        pages,
    })
}

fn sheet_layout(design: &Design) -> Result<Vec<[f32; 2]>, String> {
    let layout = pdf_sheet_layout(design.artwork_diameter_mm());
    if layout.is_empty() {
        return Err("Button artwork is too large for an A4 page".into());
    }
    Ok(layout)
}

struct PrintSheet {
    pdf: Pdf,
    next_ref: Ref,
    page_tree: Ref,
    pages: Vec<Ref>,
    vector_sources: HashMap<String, resvg::usvg::Tree>,
}

impl PrintSheet {
    fn new() -> Self {
        let mut next_ref = Ref::new(1);
        let catalog = next_ref.bump();
        let page_tree = next_ref.bump();
        let mut pdf = Pdf::new();
        pdf.catalog(catalog).pages(page_tree);
        Self {
            pdf,
            next_ref,
            page_tree,
            pages: Vec::new(),
            vector_sources: HashMap::new(),
        }
    }

    fn add_badge(&mut self, design: &Design) -> Result<(Ref, f32), String> {
        let svg = badge_svg(design, &mut self.vector_sources)?;
        let mut options = svg_options();
        options.image_href_resolver.resolve_string = Box::new(|id, _| {
            self.vector_sources
                .get(id)
                .cloned()
                .map(resvg::usvg::ImageKind::SVG)
        });
        let tree = resvg::usvg::Tree::from_str(&svg, &options)
            .map_err(|error| format!("Could not prepare PDF artwork: {error}"))?;
        let options = svg2pdf::ConversionOptions {
            embed_text: false,
            ..Default::default()
        };
        let (chunk, badge) = svg2pdf::to_chunk(&tree, options)
            .map_err(|error| format!("Could not convert artwork to PDF: {error}"))?;
        let mut refs = HashMap::new();
        let chunk = chunk.renumber(|old| *refs.entry(old).or_insert_with(|| self.next_ref.bump()));
        self.pdf.extend(&chunk);
        Ok((refs[&badge], design.artwork_diameter_mm() * POINTS_PER_MM))
    }

    fn add_page(&mut self, placements: impl IntoIterator<Item = ([f32; 2], (Ref, f32))>) {
        let page_id = self.next_ref.bump();
        let content_id = self.next_ref.bump();
        let mut page = self.pdf.page(page_id);
        page.parent(self.page_tree);
        page.media_box(Rect::new(
            0.0,
            0.0,
            A4_WIDTH_MM * POINTS_PER_MM,
            A4_HEIGHT_MM * POINTS_PER_MM,
        ));
        page.contents(content_id);
        let mut resources = page.resources();
        let mut objects = resources.x_objects();
        let mut added = std::collections::HashSet::new();
        let mut content = Content::new();
        for ([x, y], (badge, size)) in placements {
            let name = format!("Badge{}", badge.get());
            let name = Name(name.as_bytes());
            if added.insert(badge) {
                objects.pair(name, badge);
            }
            content
                .save_state()
                .transform([size, 0.0, 0.0, size, x * POINTS_PER_MM, y * POINTS_PER_MM])
                .x_object(name)
                .restore_state();
        }
        objects.finish();
        resources.finish();
        page.finish();
        self.pdf.stream(content_id, &content.finish());
        self.pages.push(page_id);
    }

    fn save(mut self, path: &Path) -> Result<(), String> {
        self.pdf
            .pages(self.page_tree)
            .count(self.pages.len() as i32)
            .kids(self.pages);
        fs::write(path, self.pdf.finish()).map_err(|error| format!("Could not save PDF: {error}"))
    }
}

fn badge_svg(
    design: &Design,
    sources: &mut HashMap<String, resvg::usvg::Tree>,
) -> Result<String, String> {
    // Use normalized artwork coordinates. The physical SVG dimensions set the form's PDF size.
    let diameter = design.artwork_diameter_mm();
    let mut svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{diameter}mm" height="{diameter}mm" viewBox="0 0 1 1"><defs><clipPath id="trim"><circle cx=".5" cy=".5" r=".5"/></clipPath></defs><g clip-path="url(#trim)">"#
    );
    let mut raster = design.clone();
    raster.elements.clear();
    let mut pending = design.background_style != BackgroundStyle::None;
    if pending && let Some(background) = &design.background_image {
        let asset = design.asset(&background.asset_id)?;
        if asset.format == "svg" {
            let href = vector_href(sources, &background.asset_id, asset)?;
            let ratio = background.aspect_ratio.max(0.01);
            let width = ratio.max(1.0);
            let height = (1.0 / ratio).max(1.0);
            solid_background(&mut svg, design);
            svg_image(
                &mut svg,
                href,
                [(1.0 - width) / 2.0, (1.0 - height) / 2.0, width, height],
            );
            pending = false;
        }
    } else if design.background_style == BackgroundStyle::Solid {
        solid_background(&mut svg, design);
        pending = false;
    }

    for element in design.elements.iter().filter(|element| element.visible) {
        if let ElementKind::Image {
            asset_id,
            width,
            aspect_ratio,
            bleed_to_square,
        } = &element.kind
            && (!bleed_to_square || element.appearance.image_fit == ImageFit::Cover)
            && element.appearance.outline_width == 0.0
            && let asset = design.asset(asset_id)?
            && asset.format == "svg"
        {
            if pending {
                append_raster(&mut svg, &raster)?;
                pending = false;
            }
            raster.elements.clear();
            raster.background_style = BackgroundStyle::None;
            raster.background_image = None;
            let href = vector_href(sources, asset_id, asset)?;
            place_vector(
                &mut svg,
                element,
                href,
                *width,
                *aspect_ratio,
                *bleed_to_square,
            );
        } else {
            if !pending {
                raster.background_style = BackgroundStyle::None;
                raster.background_image = None;
            }
            raster.elements.push(element.clone());
            pending = true;
        }
    }
    if pending {
        append_raster(&mut svg, &raster)?;
    }
    svg.push_str("</g></svg>");
    Ok(svg)
}

fn solid_background(svg: &mut String, design: &Design) {
    let c = design.background;
    write!(
        svg,
        r##"<rect width="1" height="1" fill="#{:02x}{:02x}{:02x}" fill-opacity="{}"/>"##,
        c.red,
        c.green,
        c.blue,
        c.alpha as f32 / 255.0
    )
    .unwrap();
}

fn append_raster(svg: &mut String, design: &Design) -> Result<(), String> {
    let pixels = (design.artwork_diameter_mm() / 25.4 * RASTER_DPI).round() as u32;
    let png = render_project_preview_png(design, pixels)?;
    let href = format!("data:image/png;base64,{}", STANDARD.encode(png));
    svg_image(svg, &href, [0.0, 0.0, 1.0, 1.0]);
    Ok(())
}

fn vector_href<'a>(
    sources: &mut HashMap<String, resvg::usvg::Tree>,
    id: &'a str,
    asset: &ImageAsset,
) -> Result<&'a str, String> {
    if !id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("Invalid vector artwork asset ID".into());
    }
    if let Entry::Vacant(entry) = sources.entry(id.to_owned()) {
        entry.insert(parse_svg(&asset.data)?);
    }
    Ok(id)
}

fn place_vector(
    svg: &mut String,
    element: &Element,
    href: &str,
    width: f32,
    ratio: f32,
    bleed: bool,
) {
    let ratio = ratio.max(0.01);
    let [x, y] = element.position.map(|value| 0.5 + value * 0.5);
    let [sx, sy] = [element.flip_x, element.flip_y].map(|flip| if flip { -1 } else { 1 });
    let rotation = element.rotation;
    let opacity = element.opacity as f32 / 255.0;
    write!(svg, r#"<g transform="translate({x} {y}) rotate({rotation}) scale({sx} {sy})" opacity="{opacity}">"#).unwrap();
    let appearance = &element.appearance;
    if appearance.image_fit == ImageFit::Cover {
        let frame_ratio = if bleed {
            1.0
        } else {
            appearance.image_frame_aspect.unwrap_or(1.0)
        };
        let height = width / frame_ratio;
        // The raster renderer applies crop pan before flipping the cropped image.
        let (u, v) = image_crop_uv(ratio, frame_ratio, appearance.crop_pan);
        let image_width = width / (u[1] - u[0]);
        let image_height = height / (v[1] - v[0]);
        let left = -width / 2.0;
        let top = -height / 2.0;
        write!(svg, r#"<svg x="{left}" y="{top}" width="{width}" height="{height}" viewBox="0 0 {width} {height}" overflow="hidden">"#).unwrap();
        svg_image(
            svg,
            href,
            [
                -u[0] * image_width,
                -v[0] * image_height,
                image_width,
                image_height,
            ],
        );
        svg.push_str("</svg>");
    } else {
        let fitted_width = appearance
            .image_frame_aspect
            .map_or(width, |frame| width.min(width / frame * ratio));
        let height = fitted_width / ratio;
        svg_image(
            svg,
            href,
            [-fitted_width / 2.0, -height / 2.0, fitted_width, height],
        );
    }
    svg.push_str("</g>");
}

fn svg_image(svg: &mut String, href: &str, [x, y, width, height]: [f32; 4]) {
    write!(svg, r#"<image x="{x}" y="{y}" width="{width}" height="{height}" preserveAspectRatio="none" href="{href}"/>"#).unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ShapeKind;

    #[test]
    fn identical_series_buttons_share_one_embedded_badge() {
        let temp = tempfile::tempdir().unwrap();
        let mut design = Design::default();
        design.elements.clear();
        design.add_text("{{name}}".into());
        let row = |name: &str| HashMap::from([("name".to_owned(), name.to_owned())]);
        let count = |rows: &[HashMap<String, String>]| {
            let out = temp.path().join("series.pdf");
            let summary = export_pdf_series(&design, rows, &out).unwrap();
            assert_eq!(summary.buttons, rows.len());
            image_streams(&lopdf::Document::load(&out).unwrap()).count()
        };
        let single = count(&[row("Ada")]);
        assert_eq!(count(&[row("Ada"), row("Ada"), row("Ada")]), single);
        assert_eq!(count(&[row("Ada"), row("Linus"), row("Ada")]), single * 2);
    }

    #[test]
    fn embedded_vector_artwork_stays_vector_in_sheet_and_series() {
        let temp = tempfile::tempdir().unwrap();
        let artwork = temp.path().join("artwork.svg");
        let source = br##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="50">
            <defs><linearGradient id="color"><stop stop-color="#f00"/>
                <stop offset="1" stop-color="#00f"/></linearGradient></defs>
            <rect width="100" height="50" fill="url(#color)"/>
        </svg>"##;
        fs::write(&artwork, source).unwrap();
        let mut design = Design::default();
        design.elements.clear();
        design.background_style = BackgroundStyle::None;
        let (asset, ratio) = design.import_asset_path(&artwork).unwrap();
        assert_eq!(ratio, 2.0);
        design.add_image(asset.clone(), ratio);
        fs::remove_file(artwork).unwrap();
        let bytes = design.to_project_json().unwrap();
        let mut design = Design::from_project_json(&bytes, None).unwrap();
        assert_eq!(design.asset(&asset).unwrap().data.as_slice(), source);

        let out = temp.path().join("sheet.pdf");
        export_pdf_sheet(&design, &out).unwrap();
        let vector = lopdf::Document::load(&out).unwrap();
        assert!(has_gradient(&vector));
        assert_eq!(image_streams(&vector).count(), 0);

        design.add_shape(ShapeKind::Circle);
        export_pdf_series(&design, &[HashMap::new()], &out).unwrap();
        let mixed = lopdf::Document::load(&out).unwrap();
        assert!(has_gradient(&mixed));
        let expected = (design.artwork_diameter_mm() / 25.4 * RASTER_DPI).round() as i64;
        let images = image_streams(&mixed).collect::<Vec<_>>();
        assert!(!images.is_empty());
        for image in images {
            assert_eq!(image.get(b"Width").unwrap().as_i64().unwrap(), expected);
            assert_eq!(
                image.get(b"Filter").unwrap().as_name().unwrap(),
                b"FlateDecode"
            );
        }
    }

    fn image_streams(pdf: &lopdf::Document) -> impl Iterator<Item = &lopdf::Dictionary> {
        pdf.objects.values().filter_map(|object| {
            let dict = &object.as_stream().ok()?.dict;
            (dict.get(b"Subtype").ok()?.as_name().ok()? == b"Image").then_some(dict)
        })
    }

    fn has_gradient(pdf: &lopdf::Document) -> bool {
        pdf.objects
            .values()
            .any(|object| object.as_dict().is_ok_and(|dict| dict.has(b"ShadingType")))
    }
}
