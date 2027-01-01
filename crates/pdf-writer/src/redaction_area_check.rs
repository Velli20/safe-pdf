//! The check that nothing is left in an area of a page.

use pdf_content_stream::ContentStream;
use pdf_content_stream_operators::variants::PdfOperatorVariant as Operator;
use pdf_document::document::PdfDocument;
use pdf_graphics::{
    ConvexArea, PaintMode, pdf_path::PdfPath, point::Point, polyline::Polyline, quad::Quad,
    rect::Rect,
};
use pdf_image::PdfImage;
use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
    stream::StreamObject,
};
use pdf_page_content::{PageContent, PageObject, PageObjectKind, TextObject};
use pdf_resources::{form::FormXObject, resources::Resources};
use pdf_text_engine::FontSystem;

use crate::{
    redaction_images::{areas_in_image, areas_in_pixels},
    resource_builder::{ResourceBuilder, ResourceCategory},
};

/// How much of an area is not checked, in fractions of its size, since numbers are rounded.
const TOLERANCE: f32 = 0.005;
/// How far the corners of the box for an area can be from it.
const MARK_TOLERANCE: f32 = 0.1;
/// How deeply forms are followed.
const DEEPEST: usize = 30;

/// Looks for content in the areas of a page.
pub(crate) struct PageCheck<'a> {
    /// The document.
    document: &'a PdfDocument,
    /// The entries of the page.
    page: Dictionary,
    /// What the page draws.
    content: CheckedContent,
    /// The areas, where boxes can be.
    areas: &'a [&'a Quad],
    /// Loads fonts.
    fonts: &'a FontSystem,
}

/// Looks for content in one of them.
struct AreaCheck<'a> {
    /// The page.
    page: &'a PageCheck<'a>,
    /// Most of the area, which not even the edge of anything can be in.
    inside: ConvexArea,
}

/// Content with the resources it uses.
struct CheckedContent {
    /// The content.
    content: PageContent,
    /// The resources.
    resources: ResourceBuilder,
}

impl<'a> PageCheck<'a> {
    /// Reads the page at `index` of `document` to check `areas` of it; `None` when that cannot be
    /// read.
    pub(crate) fn read(
        document: &'a PdfDocument,
        index: usize,
        areas: &'a [&'a Quad],
        fonts: &'a FontSystem,
    ) -> Option<Self> {
        let reader = document.objects();
        let page: Dictionary = reader
            .read_indirect(document.get_page(index)?.object_id?)
            .ok()?;
        let stream: Option<ContentStream> = reader.optional(&page, b"Contents").ok()?;
        let resources: Option<ResourceBuilder> = reader.optional(&page, b"Resources").ok()?;
        let resources = resources.unwrap_or_default();
        let used: Resources = reader.read(&resources.dictionary()).ok()?;
        Some(Self {
            document,
            page,
            content: CheckedContent {
                content: PageContent::read(stream.unwrap_or_default(), &used, fonts),
                resources,
            },
            areas,
            fonts,
        })
    }

    /// Whether nothing is in the areas but the boxes that mark them.
    pub(crate) fn is_clear(&self) -> bool {
        self.areas.iter().all(|area| {
            let center = Point::weighted_sum(area.corners.map(|corner| (corner, 0.25)));
            let inside = ConvexArea::new(&Quad {
                corners: area.corners.map(|corner| corner.lerp(center, TOLERANCE)),
            });
            inside.is_some_and(|inside| AreaCheck { page: self, inside }.is_clear())
        })
    }
}

impl AreaCheck<'_> {
    /// Whether nothing is in the area but boxes.
    fn is_clear(&self) -> bool {
        self.are_annotations_clear() && self.is_content_clear(&self.page.content, 0)
    }

    /// Whether no annotation reaches into the area.
    fn are_annotations_clear(&self) -> bool {
        let reader = self.page.document.objects();
        let annotations = reader.optional::<Vec<Dictionary>>(&self.page.page, b"Annots");
        annotations.is_ok_and(|annotations| {
            annotations.into_iter().flatten().all(|annotation| {
                let rect: Option<Rect> = reader.lenient(&annotation, b"Rect");
                rect.is_some_and(|rect| !self.covers(Quad::from(rect.normalized())))
            })
        })
    }

    /// Whether `quad` reaches into the area.
    fn covers(&self, quad: Quad) -> bool {
        self.inside.overlaps(&quad.corners)
    }

    /// Whether nothing that `checked` draws, `depth` levels deep, is in the area.
    fn is_content_clear(&self, checked: &CheckedContent, depth: usize) -> bool {
        let mut objects = checked.content.objects.iter();
        objects.all(|object| match &object.kind {
            PageObjectKind::Text(text) => self.is_text_clear(object, text),
            PageObjectKind::Path(path) => {
                self.is_path_clear(object, path.paint_mode, &checked.content)
            }
            PageObjectKind::Image => self.is_image_clear(object, checked).unwrap_or(false),
            PageObjectKind::Form => {
                let form = self.form_content(object, checked);
                let is_clear = |form| self.is_content_clear(&form, depth.saturating_add(1));
                depth < DEEPEST && form.is_some_and(is_clear)
            }
            // A gradient without a shape of its own.
            PageObjectKind::Shading => true,
        })
    }

    /// Whether all glyphs of `text` are clear of the area.
    fn is_text_clear(&self, object: &PageObject, text: &TextObject) -> bool {
        let Some(text_to_page) = object.text_to_page() else {
            return false;
        };
        let mut glyphs = text.glyphs.iter();
        !text.glyphs.is_empty()
            && glyphs.all(|glyph| {
                let cell = Quad::from(glyph.cell).transformed(&text_to_page);
                !self.covers(cell)
            })
    }

    /// Whether the path `object` is clear of the area, or marks it.
    fn is_path_clear(&self, object: &PageObject, paint: PaintMode, content: &PageContent) -> bool {
        let operators = content.stream.operators.get(object.operators.clone());
        let mut path = PdfPath::default();
        for operator in operators.unwrap_or_default() {
            operator.extend_path(&mut path);
        }
        let subpaths = path.flattened(&object.transform);
        subpaths.iter().all(|subpath| {
            let is_filled = paint.fills() && self.inside.overlaps(&subpath.points);
            let is_stroked = paint.strokes()
                && subpath
                    .segments()
                    .any(|line| self.inside.cut_out_of_line(line, 0.0) != [line]);
            !(is_filled || is_stroked) || self.is_mark(subpath)
        })
    }

    /// Whether `outline` is the box that marks an area. Those of other areas can reach into this
    /// one.
    fn is_mark(&self, outline: &Polyline) -> bool {
        let is_near = |point: &Point, corner: &Point| {
            (point.x - corner.x).abs() < MARK_TOLERANCE
                && (point.y - corner.y).abs() < MARK_TOLERANCE
        };
        outline.points.len() == 4
            && self.page.areas.iter().any(|mark| {
                let mut corners = outline.points.iter().zip(&mark.corners);
                corners.all(|(point, corner)| is_near(point, corner))
            })
    }

    /// Whether all pixels of the image `object` in the area are zero; `None` when it cannot be
    /// read.
    fn is_image_clear(&self, object: &PageObject, checked: &CheckedContent) -> Option<bool> {
        let image = Quad::from(Rect::UNIT_RECT).transformed(&object.transform);
        if !self.covers(image) {
            return Some(true);
        }
        let operators = &checked.content.stream.operators;
        let Operator::InvokeXObject { name } = operators.get(object.operators.start)? else {
            return Some(false);
        };
        let image = checked.resources.get(ResourceCategory::XObject, name)?;
        let image: PdfImage = self.page.document.objects().read(image).ok()?;
        let inside = std::slice::from_ref(&self.inside);
        let areas = areas_in_image(inside, &object.transform)?;
        let areas = areas_in_pixels(&areas, &image.size())?;
        let as_it_is = image.overwrite(&[]).ok()?;
        Some(image.overwrite(&areas).ok()? == as_it_is)
    }

    /// What the form `object` draws.
    fn form_content(&self, object: &PageObject, around: &CheckedContent) -> Option<CheckedContent> {
        let operators = &around.content.stream.operators;
        let Operator::InvokeXObject { name } = operators.get(object.operators.start)? else {
            return None;
        };
        let ObjectVariant::Reference(form) =
            around.resources.get(ResourceCategory::XObject, name)?
        else {
            return None;
        };
        self.read_form(*form, object, around)
    }

    /// Reads the form `form`, which `object` of `around` paints.
    fn read_form(
        &self,
        form: ObjectId,
        object: &PageObject,
        around: &CheckedContent,
    ) -> Option<CheckedContent> {
        let reader = self.page.document.objects();
        let stream: StreamObject = reader.read_indirect(form).ok()?;
        let own: Option<ResourceBuilder> =
            reader.optional(&stream.dictionary, b"Resources").ok()?;
        let resources = own.unwrap_or_else(|| around.resources.clone());
        let used: Resources = reader.read(&resources.dictionary()).ok()?;
        let form: FormXObject = reader.read_indirect(form).ok()?;
        let content = around
            .content
            .read_form(object, form, &used, self.page.fonts);
        Some(CheckedContent { content, resources })
    }
}
