//! Links in laid out text, and the places they lead to.

use pdf_annotation_core::{
    kind::AnnotationKind,
    metadata::{AnnotationFlags, AnnotationMetadata},
    models::{AnnotationContent, NewAnnotation, PageIndex},
    pdf_data::{
        AnnotationAction, AnnotationDestination, ExplicitDestination, GoToAction, LinkInteraction,
        UriAction,
    },
    style::ResolvedStyle,
};
use pdf_graphics::{geometry::Bounds, point::Point, quad::Quad, transform::Transform};
use pdf_object_writer::ObjectRef;
use pdf_structure::StructureElementId;

use crate::{
    error::WriteResult,
    layout_character::{LayoutCharacter, SOFT_HYPHEN},
    layout_paragraph::TextRun,
    layout_target::FlowTarget,
    page::Page,
};

/// What text opens when it is clicked.
#[derive(Debug, Clone, PartialEq)]
pub struct TextLink {
    /// What happens.
    pub action: AnnotationAction,
    /// The description read out for the link, or `None` to use the linked text.
    pub description: Option<String>,
}

impl TextLink {
    /// A link to a web page or another resource. `uri` has to be percent-encoded.
    #[must_use]
    pub fn to_uri(uri: &str) -> Self {
        Self::new(AnnotationAction::Uri(UriAction {
            uri: uri.as_bytes().into(),
            is_map: None,
        }))
    }

    /// A link to a named place in the document, such as a
    /// [`Paragraph::destination`](crate::Paragraph::destination). It may be named later, but
    /// the link does nothing if it never is.
    #[must_use]
    pub fn to_destination(name: &str) -> Self {
        Self::new(AnnotationAction::GoTo(GoToAction {
            destination: AnnotationDestination::Named {
                name: name.as_bytes().into(),
            },
        }))
    }

    /// A link that runs `action`, described by its text.
    fn new(action: AnnotationAction) -> Self {
        Self {
            action,
            description: None,
        }
    }
}

/// The part of a link that is on one page.
pub(crate) struct PlacedLink {
    /// The structure element of the link.
    element: StructureElementId,
    /// What it does.
    action: AnnotationAction,
    /// The description read out for it.
    description: String,
    /// The areas of its text, on the displayed page.
    quads: Vec<Quad>,
}

impl PlacedLink {
    /// Creates the link `link` around the text that `runs` start with, without an area.
    pub(crate) fn new(element: StructureElementId, link: &TextLink, runs: &[TextRun]) -> Self {
        let linked_text = || {
            runs.iter()
                .take_while(|run| run.link.as_ref() == Some(link))
                .flat_map(|run| run.text.chars())
                .filter(|character| *character != SOFT_HYPHEN)
                .map(|character| {
                    if character.ends_line() {
                        ' '
                    } else {
                        character
                    }
                })
                .collect()
        };
        Self {
            element,
            action: link.action.clone(),
            description: link.description.clone().unwrap_or_else(linked_text),
            quads: Vec::new(),
        }
    }

    /// The annotation of the link on the page at `page`, whose user space `matrix` maps to.
    fn annotation(self, page: PageIndex, matrix: &Transform) -> NewAnnotation {
        let quads: Vec<_> = self
            .quads
            .iter()
            .map(|quad| quad.transformed(matrix))
            .collect();
        let bounds = quads
            .iter()
            .filter_map(Quad::bounds)
            .reduce(|bounds, quad| bounds.union(&quad));
        NewAnnotation {
            metadata: AnnotationMetadata {
                flags: AnnotationFlags::PRINT,
                ..AnnotationMetadata::default()
            },
            page,
            content: AnnotationContent {
                bounds,
                style: ResolvedStyle::default(),
                text: self.description,
                payload: AnnotationKind::Link(LinkInteraction {
                    quads: Some(quads),
                    action: Some(self.action),
                    ..LinkInteraction::default()
                }),
            },
        }
    }
}

/// A place with a name.
pub(crate) struct NamedPlace {
    /// The name.
    pub(crate) name: String,
    /// The top left corner of what is there, on the displayed page.
    pub(crate) position: Point,
}

/// What a page needs besides its content, found while drawing it.
#[derive(Default)]
pub(crate) struct PageMarks {
    /// The links.
    links: Vec<PlacedLink>,
    /// The named places.
    pub(crate) places: Vec<NamedPlace>,
}

impl PageMarks {
    /// Adds `quad` to the area of the link with the structure element `element`, which
    /// `create` creates when the page has nothing of it yet.
    pub(crate) fn add_link_area(
        &mut self,
        element: StructureElementId,
        quad: Quad,
        create: impl FnOnce() -> PlacedLink,
    ) {
        if let Some(link) = self.links.iter_mut().find(|link| link.element == element) {
            link.quads.push(quad);
            return;
        }
        let mut link = create();
        link.quads.push(quad);
        self.links.push(link);
    }

    /// Adds the links and names to `page`, the page added to `target` last. `matrix` maps
    /// the displayed page to its user space.
    ///
    /// # Errors
    /// Fails when a place of an existing document has one of the names, or the document has no
    /// object numbers left.
    pub(crate) fn add_to(
        self,
        target: &mut FlowTarget<'_>,
        page: ObjectRef<Page>,
        matrix: &Transform,
    ) -> WriteResult<()> {
        let index = target.last_page()?;
        let elements: Vec<_> = self.links.iter().map(|link| link.element).collect();
        let links: Vec<_> = self
            .links
            .into_iter()
            .map(|link| link.annotation(index, matrix))
            .collect();
        let annotations = target.add_links(page, &links)?;
        let assets = target.assets();
        for (element, annotation) in elements.into_iter().zip(annotations) {
            assets.attach_annotation(element, annotation, page);
        }
        for place in self.places {
            let position = matrix.map_point(place.position);
            let destination = ExplicitDestination::Xyz {
                page: page.id().into(),
                left: Some(position.x.into()),
                top: Some(position.y.into()),
                zoom: None,
            };
            target.name_destination(&place.name, destination)?;
        }
        Ok(())
    }
}
