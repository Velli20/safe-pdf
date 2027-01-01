//! Reading the content of a page together with that of its forms.

use std::sync::Arc;

use pdf_content_stream::ContentStream;
use pdf_content_stream_operators::variants::PdfOperatorVariant as Operator;
use pdf_document::page::PdfPage;
use pdf_resources::{form::FormXObject, resource::Resource, resources::Resources};
use pdf_text_engine::FontSystem;

use crate::{
    content_interpreter::ContentInterpreter,
    content_place::ContentPlace,
    page_object::{PageObject, PageObjectKind},
};

/// How deep forms are read within others, as when they are drawn.
const DEEPEST_FORM: usize = 40;
/// How many forms of a page are read. Nested ones can repeat each other without limit.
const MOST_FORMS: usize = 4096;

/// What one content stream paints.
pub(crate) struct ContentPart<'a> {
    /// The objects in drawing order.
    pub(crate) objects: Vec<PageObject>,
    /// The operators that paint them.
    pub(crate) operators: &'a [Operator],
    /// What names in the operators refer to.
    pub(crate) resources: &'a Resources,
    /// Where it is on the page.
    pub(crate) place: ContentPlace,
}

/// Visits what a page paints, followed by what each of its forms does.
pub(crate) struct ContentReader<'a, V> {
    /// Loads fonts and lays out text.
    fonts: &'a FontSystem,
    /// Where fonts are that the resources of the content lack.
    fallback_fonts: Option<&'a Resources>,
    /// Receives each content stream.
    visit: V,
    /// The forms around what is read now.
    open_forms: Vec<Arc<FormXObject>>,
    /// How many more forms are read.
    forms_left: usize,
}

impl<'a, V: FnMut(ContentPart<'_>)> ContentReader<'a, V> {
    /// Starts to read for `visit`.
    pub(crate) fn new(
        fonts: &'a FontSystem,
        fallback_fonts: Option<&'a Resources>,
        visit: V,
    ) -> Self {
        Self {
            fonts,
            fallback_fonts,
            visit,
            open_forms: Vec::new(),
            forms_left: MOST_FORMS,
        }
    }

    /// Visits what can be seen of `content`, the parsed content of `page`. There is nothing on a
    /// page without content or a usable page box.
    pub(crate) fn read_page(&mut self, page: &PdfPage, content: Option<&ContentStream>) {
        let (Some(content), Some(visible)) = (content, page.page_bounds(None)) else {
            return;
        };
        let resources = page.resources.clone().unwrap_or_default();
        let place = ContentPlace::within(*visible.bounds());
        self.read(&content.operators, &resources, &place);
    }

    /// Visits what `operators` paint at `place`, and then what the forms among that do.
    pub(crate) fn read(
        &mut self,
        operators: &[Operator],
        resources: &Resources,
        place: &ContentPlace,
    ) {
        let objects = ContentInterpreter::new(resources, self.fonts)
            .with_fallback_fonts(self.fallback_fonts)
            .starting_at(place)
            .interpret(operators);
        let forms: Vec<PageObject> = objects
            .iter()
            .filter(|object| matches!(object.kind, PageObjectKind::Form))
            .cloned()
            .collect();
        (self.visit)(ContentPart {
            objects,
            operators,
            resources,
            place: *place,
        });
        for object in &forms {
            self.read_form(object, operators, resources, place);
        }
    }

    /// Visits what the form does that `object`, one of those `operators` paint at `place`, stands
    /// for.
    fn read_form(
        &mut self,
        object: &PageObject,
        operators: &[Operator],
        resources: &Resources,
        place: &ContentPlace,
    ) {
        let Some(forms_left) = self.forms_left.checked_sub(1) else {
            return;
        };
        self.forms_left = forms_left;
        let Some(Operator::InvokeXObject { name }) = operators.get(object.operators.start) else {
            return;
        };
        let Some(resource) = resources.xobject(name) else {
            return;
        };
        let Resource::Form(form) = resource.as_ref() else {
            return;
        };
        let Ok(form) = form.get() else {
            return;
        };
        // Damaged forms can contain themselves. Like drawing, this does not follow them.
        let is_open = self.open_forms.iter().any(|open| Arc::ptr_eq(open, &form));
        if is_open || self.open_forms.len() >= DEEPEST_FORM {
            return;
        }
        let place = place.of_form(object, &form);
        if place.is_hidden() {
            return;
        }
        // A form without resources uses those of the content that paints it.
        let own = form.resources.as_ref().and_then(|own| own.get().ok());
        let resources = own.as_deref().unwrap_or(resources);
        self.open_forms.push(Arc::clone(&form));
        self.read(&form.content_stream.operators, resources, &place);
        self.open_forms.pop();
    }
}
