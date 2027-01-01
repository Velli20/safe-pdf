//! Commands that write an edited document.

use std::{io::Write, path::PathBuf};

use pdf_graphics::{QuarterTurn, rect::Rect, transform::Transform};
use pdf_page_content::PageObjectId;
use pdf_writer::{
    DrawingOrder, FormUses, ImageFit, ObjectStyle, PageCopyReport, RefusedReplacement,
    RenamedField, WriteError,
};
use safe_pdf::{Editor, SaveMode, TextQuery};

use crate::{
    cli_error::{CliError, open_document, read_file, write_file},
    form_command::FormImport,
    form_path::FormPath,
    page_list::PageList,
    paragraph_command::ParagraphCommand,
    stamp_command::{PageBandsCommand, StampRemoval, WatermarkCommand},
};

/// A command that writes an edited document.
pub(crate) struct EditCommand {
    /// The file to write.
    pub(crate) output: PathBuf,
    /// Whether the changes are appended to the original file.
    pub(crate) is_incremental: bool,
    /// The change.
    pub(crate) edit: PageEdit,
}

/// A change to one page or all of them.
pub(crate) enum PageEdit {
    /// Replaces text wherever it occurs.
    ReplaceText {
        /// What to find.
        query: TextQuery,
        /// The new text.
        new: String,
        /// The font file for characters the page has no font for.
        font: Option<PathBuf>,
        /// Whether text is also found across lines, and the lines of the paragraphs around it are
        /// broken again.
        is_reflowed: bool,
    },
    /// Changes the look of paragraphs.
    StyleParagraphs(ParagraphCommand),
    /// Changes one object.
    ChangeObject {
        /// The object.
        target: ObjectTarget,
        /// The change.
        change: ObjectChange,
    },
    /// Draws a copy of an object above everything on another page.
    CopyObject {
        /// The object.
        object: PageObjectId,
        /// The form it is in, if any.
        form: FormPath,
        /// The document it is in, unless that is the edited one.
        source: Option<OtherDocument>,
        /// The index of the page to draw it on.
        to: usize,
        /// The distance it moves.
        offset: Transform,
    },
    /// Moves the page to this index.
    Move(usize),
    /// Removes all other pages.
    Extract(PageList),
    /// Inserts a copy of the page after it.
    Duplicate,
    /// Inserts pages of another document.
    Merge {
        /// The file of the other document.
        file: PathBuf,
        /// The password it opens with.
        password: Option<String>,
        /// Its pages to insert; all of them when `None`.
        pages: Option<PageList>,
        /// The index of the page to insert them before; at the end when `None`.
        before: Option<usize>,
    },
    /// Turns the page clockwise.
    Rotate(QuarterTurn),
    /// Shows only this part of the page.
    Crop(Rect),
    /// Removes the page.
    Remove,
    /// Fills values into the form.
    ImportForm(FormImport),
    /// Adds a watermark to pages.
    AddWatermark(WatermarkCommand),
    /// Adds a header and footer to pages.
    AddPageBands(PageBandsCommand),
    /// Removes headers, footers and watermarks from pages.
    RemoveStamps(StampRemoval),
}

/// Another document than the edited one.
pub(crate) struct OtherDocument {
    /// Its file.
    pub(crate) file: PathBuf,
    /// The password it opens with.
    pub(crate) password: Option<String>,
}

/// An object on a page or in a form.
pub(crate) struct ObjectTarget {
    /// The identity of the object in the content that it is in.
    pub(crate) object: usize,
    /// The form it is in, if any.
    pub(crate) form: FormPath,
    /// The uses of that form that change.
    pub(crate) uses: FormUses,
}

/// A change to one object.
pub(crate) enum ObjectChange {
    /// Removes it.
    Delete,
    /// Moves, scales and turns it.
    Move {
        /// The distance to the right.
        x: f32,
        /// The distance up.
        y: f32,
        /// The factor it grows by around its center.
        scale: Option<f32>,
        /// The clockwise angle it turns by around its center, in degrees.
        rotation: Option<f32>,
    },
    /// Changes its look.
    Style(ObjectStyle),
    /// Draws another image instead.
    ReplaceImage {
        /// The image file.
        file: PathBuf,
        /// Whether it fills the place without keeping its proportions.
        is_stretched: bool,
    },
    /// Shows only this part of an image, in the unit square that it fills.
    Crop(Rect),
    /// Draws a copy of it above everything.
    Duplicate {
        /// The distance to the right.
        x: f32,
        /// The distance up.
        y: f32,
    },
    /// Moves it in the drawing order.
    Arrange(DrawingOrder),
}

impl EditCommand {
    /// Whether the selected page is one of another document than the edited one.
    pub(crate) fn selects_other_document(&self) -> bool {
        matches!(
            self.edit,
            PageEdit::CopyObject {
                source: Some(_),
                ..
            }
        )
    }

    /// Edits the page at `page`, or for text all pages, and writes the result.
    pub(crate) fn run(
        &self,
        mut editor: Editor,
        page: Option<usize>,
        page_count: usize,
        out: &mut impl Write,
    ) -> Result<(), CliError> {
        match &self.edit {
            PageEdit::ReplaceText {
                query,
                new,
                font,
                is_reflowed,
            } => {
                let font = match font {
                    Some(path) => Some(editor.embed_font(read_file(path)?)?),
                    None => None,
                };
                let pages = page.map_or(0..page_count, |page| page..page.saturating_add(1));
                let mut replaced = 0_usize;
                let mut refused = 0_usize;
                for page in pages {
                    if !*is_reflowed {
                        let found = editor.replace_text(page, query, new, font)?;
                        replaced = replaced.saturating_add(found);
                        continue;
                    }
                    let report = editor.replace_text_reflowed(page, query, new, font)?;
                    replaced = replaced.saturating_add(report.replaced);
                    for RefusedReplacement { spans, reason } in report.refused {
                        refused = refused.saturating_add(spans.len());
                        let page = page.saturating_add(1);
                        let count = spans.len();
                        writeln!(out, "note: {count} not replaced on page {page}: {reason}")?;
                    }
                }
                if replaced == 0 {
                    let text = query.text.clone();
                    return Err(if refused == 0 {
                        CliError::TextNotFound(text)
                    } else {
                        CliError::TextNotReplaced(text)
                    });
                }
                writeln!(out, "replaced {replaced} occurrences")?;
            }
            PageEdit::StyleParagraphs(command) => {
                command.run(&mut editor, page, page_count, out)?;
            }
            PageEdit::ChangeObject { target, change } => {
                change.apply(&mut editor, page.unwrap_or_default(), target)?;
            }
            PageEdit::Move(to) | PageEdit::CopyObject { to, .. } if *to >= page_count => {
                return Err(CliError::NoSuchPage {
                    index: *to,
                    count: page_count,
                });
            }
            PageEdit::CopyObject {
                object,
                form,
                source,
                to,
                offset,
            } => {
                let page = page.unwrap_or_default();
                let form = form.forms.as_slice();
                let copied = match source {
                    Some(OtherDocument { file, password }) => {
                        let source = open_document(file, password.as_deref())?;
                        let count = source.page_count();
                        if page >= count {
                            return Err(CliError::NoSuchPage { index: page, count });
                        }
                        source.edit().copy_objects(page, form, &[*object])?
                    }
                    None => editor.copy_objects(page, form, &[*object])?,
                };
                editor.paste_objects(*to, &[], FormUses::This, &copied, offset)?;
            }
            PageEdit::Move(to) => editor.move_page(page.unwrap_or_default(), *to)?,
            PageEdit::Extract(pages) => {
                // An update would keep the other pages in the file.
                if self.is_incremental || editor.default_save_mode() == SaveMode::Incremental {
                    return Err(CliError::IncrementalExtraction);
                }
                let pages = pages.within(page_count)?.into_iter().collect();
                editor.retain_pages(&pages)?;
            }
            PageEdit::Duplicate => {
                let report = editor.duplicate_page(page.unwrap_or_default())?;
                print_report(&report, out)?;
            }
            PageEdit::Merge {
                before: Some(index),
                ..
            } if *index >= page_count => {
                return Err(CliError::NoSuchPage {
                    index: *index,
                    count: page_count,
                });
            }
            PageEdit::Merge {
                file,
                password,
                pages,
                before,
            } => {
                let source = open_document(file, password.as_deref())?;
                let pages = match pages {
                    Some(pages) => pages.within(source.page_count())?,
                    None => (0..source.page_count()).collect(),
                };
                let report = editor.import_pages(before.unwrap_or(page_count), source, &pages)?;
                writeln!(out, "inserted {} pages", pages.len())?;
                print_report(&report, out)?;
            }
            PageEdit::Rotate(turn) => editor.rotate_page(page.unwrap_or_default(), *turn)?,
            PageEdit::Crop(bounds) => editor.crop_page(page.unwrap_or_default(), *bounds)?,
            PageEdit::ImportForm(import) => import.run(&mut editor, out)?,
            PageEdit::AddWatermark(command) => command.run(&mut editor, page_count)?,
            PageEdit::AddPageBands(command) => command.run(&mut editor, page_count)?,
            PageEdit::RemoveStamps(removal) => removal.run(&mut editor, page_count, out)?,
            PageEdit::Remove => editor.remove_page(page.unwrap_or_default())?,
        }

        let mode = if self.is_incremental {
            SaveMode::Incremental
        } else {
            editor.default_save_mode()
        };
        let mut file = Vec::new();
        editor.save(mode, &mut file)?;
        write_file(&self.output, &file)?;
        writeln!(out, "wrote {}", self.output.display())?;
        if mode == SaveMode::Incremental {
            writeln!(
                out,
                "note: what was removed can be recovered from this file"
            )?;
        }
        Ok(())
    }
}

/// Tells what is not the same on copied pages.
fn print_report(report: &PageCopyReport, out: &mut impl Write) -> Result<(), CliError> {
    for RenamedField { from, to } in &report.renamed_fields {
        writeln!(
            out,
            "note: the copy of form field {from:?} is called {to:?}"
        )?;
    }
    for field in &report.unsigned_fields {
        writeln!(out, "note: the signature in {field:?} was not copied")?;
    }
    if report.lost_links > 0 {
        writeln!(
            out,
            "note: {} links lead to pages that were not copied",
            report.lost_links
        )?;
    }
    if report.lost_tags {
        writeln!(out, "note: the tags of the pages were not copied")?;
    }
    Ok(())
}

impl ObjectChange {
    /// Changes the object `target` on the page at `page`.
    fn apply(
        &self,
        editor: &mut Editor,
        page: usize,
        target: &ObjectTarget,
    ) -> Result<(), CliError> {
        let ObjectTarget { object, form, uses } = target;
        let id = PageObjectId(*object);
        let form = form.forms.as_slice();
        match self {
            Self::Delete => editor.edit_form(page, form, *uses, |page| page.delete(id))?,
            Self::Style(style) => {
                editor.edit_form(page, form, *uses, |page| page.restyle(id, style.clone()))?;
            }
            Self::Move {
                x,
                y,
                scale,
                rotation,
            } => {
                let mut matrix = Transform::identity();
                if scale.is_some() || rotation.is_some() {
                    let content = editor.form_content(page, form)?;
                    let found = content
                        .object(id)
                        .ok_or_else(|| safe_pdf::Error::from(WriteError::UnknownPageObject(id)))?;
                    let bounds = found.bounds.ok_or(CliError::InvisibleObject(*object))?;
                    let x = f32::midpoint(bounds.left, bounds.right);
                    let y = f32::midpoint(bounds.top, bounds.bottom);
                    matrix = Transform::from_translate(-x, -y);
                    let scale = scale.unwrap_or(1.0);
                    // Page coordinates grow upwards, which makes positive angles counterclockwise.
                    matrix
                        .scale(scale, scale)
                        .rotate(-rotation.unwrap_or_default().to_radians())
                        .translate(x, y);
                }
                matrix.concat(&Transform::from_translate(*x, *y));
                editor.edit_form(page, form, *uses, |page| page.transform(id, &matrix))?;
            }
            Self::Duplicate { x, y } => {
                let offset = Transform::from_translate(*x, *y);
                editor.edit_form(page, form, *uses, |page| page.duplicate(&[id], &offset))?;
            }
            Self::Arrange(order) => {
                editor.edit_form(page, form, *uses, |page| page.reorder(&[id], *order))?;
            }
            Self::Crop(visible) => {
                editor.edit_form(page, form, *uses, |page| page.crop_image(id, visible))?;
            }
            Self::ReplaceImage { file, is_stretched } => {
                let image = editor.add_image(read_file(file)?)?;
                let fit = if *is_stretched {
                    ImageFit::Fill
                } else {
                    ImageFit::Contain
                };
                editor.edit_form(page, form, *uses, |page| page.replace_image(id, image, fit))?;
            }
        }
        Ok(())
    }
}
