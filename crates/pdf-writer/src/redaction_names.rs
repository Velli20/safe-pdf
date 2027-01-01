//! Names that mean the same in every document.

/// Names of types, entries and values that PDF defines, or standard fonts, divided by spaces. A
/// document with one of them tells nothing by it.
const DEFINED_NAMES: &str = "\
    AESV2 AESV3 AFRelationship AIS ASCII85Decode ASCIIHexDecode AbsoluteColorimetric Accepted \
    AcroForm Action ActualText Adobe.PPKLite After All AllOff AllOn Alpha Alt Alternate \
    Alternates Alternative Annot Annotation Annots AnyOff AnyOn Approved Art ArtBox Article \
    Artifact Ascent Aside AuthEvent Author AvgWidth BBox Backdrop Background BaseEncoding \
    BaseFont BaseState BaseVersion BaselineShift Before Beveled BitsPerComponent \
    BitsPerCoordinate BitsPerFlag BitsPerSample Black BlackIs1 BlackPoint BleedBox Block \
    BlockAlign BlockQuote Body Border Both Bounds Btn Butt ByteRange CCITTFaxDecode CF CFM \
    CICI.SignIt CIDFont CIDFontType0 CIDFontType0C CIDFontType2 CIDSet CIDSystemInfo CIDToGIDMap \
    CMYK CMap CMapName CMapType CNS1 CalGray CalRGB Callout Cancelled Cap CapHeight Caption Caret \
    Catalog Category Center CenterWindow CharProcs CharSet CheckSum Choice Circle ClassMap \
    ClosedArrow Code ColSpan Collection Color ColorBurn ColorDodge ColorSpace Colorants Colors \
    Column Columns Comment Compatible Completed Components Confidential ContactInfo Contents \
    Coords Count Courier Courier-Bold Courier-BoldOblique Courier-Oblique Cover CreationDate \
    Creator CropBox Crypt CryptFilter Cyan DCTDecode DW2 DamagedRowsBeforeError Darken Dashed \
    Data Decimal Decode DecodeParms Default DefaultCMYK DefaultCryptFilter DefaultForPrinting \
    DefaultGray DefaultRGB Departmental Desc DescendantFonts Descent Design Dest \
    DestOutputProfile Dests DeviceCMYK DeviceGray DeviceN DeviceRGB Diamond Difference \
    Differences Direction Disc DisplayDocTitle Div Division DocMDP DocOpen DocTimeStamp Document \
    DocumentFragment Domain Draft Duplex DuplexFlipLongEdge DuplexFlipShortEdge EFF EFOpen \
    ETSI.CAdES.detached EarlyChange Embedded EmbeddedFile EmbeddedFiles Encode EncodedByteAlign \
    Encoding Encrypt EncryptMetadata EncryptedPayload End EndIndent EndOfBlock EndOfLine Event \
    Exclude Exclusion Experimental Expired Export ExportState ExtGState Extend ExtensionLevel \
    ExtensionRevision Extensions FENote False Field FieldMDP Fields Figure FileAttachment \
    Filespec Filter Final First FirstChar FirstPage Fit FitB FitBH FitBV FitH FitR FitV FitWindow \
    Flags FlateDecode Fly Font FontBBox FontDescriptor FontFamily FontFile FontFile2 FontFile3 \
    FontMatrix FontName FontStretch FontWeight Footer ForComment ForPublicRelease Form FormType \
    Formula FreeText FreeTextCallout FreeTextTypewriter FullScreen Function FunctionType \
    Functions GB1 Gamma Glitter GoTo GoTo3DView GoToE GoToR Graph Group Halftone HalftoneType \
    HardLight Header Headers Heading Height Help Helvetica Helvetica-Bold Helvetica-BoldOblique \
    Helvetica-Oblique Hide HideMenubar HideToolbar HideWindowUI Highlight Hue ICCBased IDTree IRT \
    Identity Identity-H Identity-V Image ImageB ImageC ImageI ImageMask ImportData Include Index \
    Indexed Info Ink InkList Inline InlineAlign Insert Inset Intent Interpolate Invert IsMap \
    ItalicAngle JBIG2Decode JBIG2Globals JPXDecode Japan1 JavaScript Justify Key Keywords Kids \
    Korea1 LBody LZWDecode Lab Label Lang Language Last LastChar LastModified LastPage Launch \
    Layout Lbl Leading Legal Length Length1 Length2 Length3 Lighten Limits Line LineHeight \
    LineThrough Linearized Link List ListNumbering Location Lock Locked LowerAlpha LowerRoman \
    Luminosity MCID MCR MMType1 Mac MacExpertEncoding MacRomanEncoding Magenta MarkInfo Marked \
    Mask Matrix Matte MaxLen MaxWidth Measure MediaBox Metadata MissingWidth ModDate Movie \
    Multiply Name Named Names Namespace Namespaces NeedAppearances NeedsRendering NewParagraph \
    NewWindow Next NextPage NonFullScreenPageMode NonStruct None Normal NotApproved \
    NotForPublicRelease Note NumberFormat Nums OBJR OCG OCGs OCMD OCProperties OFF OPI OPM ObjStm \
    Off OneColumn Open OpenAction OpenArrow OpenType Opt Order Ordering Outline Outlines \
    OutputCondition OutputConditionIdentifier OutputIntent OutputIntents Overlay Overline PDF \
    PDFDocEncoding Page PageElement PageIndex PageLabels PageLayout PageMode Pages Pagination \
    PaintType Panose Paperclip Paragraph Params Parent ParentTree ParentTreeNextKey Part Pattern \
    PatternType Perceptual Perms PieceInfo Placement Plaintext PolyLine Polygon Popup Predictor \
    Prefix PreserveRB Prev PrevPage Print PrintScaling PrintState Private ProcSet Process \
    Producer Projection Properties Push PushPin QuadPoints Quote RBGroups RClosedArrow RGB \
    ROpenArrow Range Reason Recipients Rect Redact Reference Registry Rejected \
    RelativeColorimetric Rendition Requirements ResetForm Resource Resources Review RichMedia \
    RoleMap Root Rotate Row RowSpan Rows Ruby RunLengthDecode SMask SMaskInData Saturation Schema \
    Scope Screen Sect Section Separation SetOCGState Shading ShadingType Sig SigFieldLock \
    SigFlags SigRef Signature Simplex SinglePage Size Slash SoftLight Sold Sound Source \
    SourceModified SpaceAfter SpaceBefore Span Speaker Split Spot Square Squiggly Stamp Standard \
    StandardEncoding Start StartIndent State StateModel StdCF StemH StemV StmF StrF StrikeOut \
    Strong StructElem StructParent StructParents StructTreeRoot Style SubFilter Subj Subject \
    SubmitForm Subscript Subtype Summary Superscript Supplement Suspects Symbol TBody TFoot THead \
    TOC TOCI TR2 Table Tabs Tag Templates Text TextAlign TextDecorationType TextIndent Thread \
    Threads Thumb TilingType Times-Bold Times-BoldItalic Times-Italic Times-Roman Title ToUnicode \
    Toggle TopSecret Trans Transform TransformMethod TransformParams Transparency Trapped TrimBox \
    True TrueType TwoColumnLeft TwoColumnRight TwoPageLeft TwoPageRight Type Type0 Type1 Type1C \
    Type3 URI URL Unchanged Underline Unix Unknown Unspecified UpperAlpha UpperRoman Usage \
    UseAttachments UseCMap UseNone UseOC UseOutlines UseThumbs UserProperties UserUnit VP Version \
    Vertices VerticesPerRow View ViewerPreferences Viewport WMode WP Warichu Watermark WhitePoint \
    Widget Width Widths Win WinAnsiEncoding Wipe XFA XHeight XML XObject XRef XRefStm XStep XYZ \
    YStep Yellow Yes ZapfDingbats Zoom adbe.pkcs7.detached space";

/// Whether PDF defines the name `name`.
pub(crate) fn is_defined(name: &str) -> bool {
    DEFINED_NAMES.split(' ').any(|defined| defined == name)
}
