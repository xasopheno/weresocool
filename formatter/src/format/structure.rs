//! How the ops that hold other terms are printed: collections and
//! compositions.
use super::*;

pub(super) fn format_collection<'a>(
    arena: &'a Arena<'a>,
    ctx: &FormatContext,
    name: &'static str,
    items: &[Term],
) -> DocBuilder<'a, Arena<'a>> {
    let inner = format_term_list(arena, ctx, items);

    // Smart grouping: try to fit on one line, otherwise break
    arena
        .text(name)
        .append(arena.text(" "))
        .append(inner)
}

/// Format overtone overlay using the O[...] notation with (f, a, g, p) tuples


pub(super) fn format_term_list<'a>(arena: &'a Arena<'a>, ctx: &FormatContext, items: &[Term]) -> DocBuilder<'a, Arena<'a>> {
    if items.is_empty() {
        return arena.text("[]");
    }

    // Format items for use inside collection brackets - no extra braces around pipe chains
    let formatted_items: Vec<_> = items.iter().map(|t| format_term_in_collection(arena, ctx, t)).collect();

    // Check if any item is complex (contains pipe chains, nested collections, etc.)
    let has_complex_item = items.iter().any(|t| is_complex_term(t));

    // For 3+ items with complex content, force multiple lines
    if items.len() >= 3 && has_complex_item {
        let sep = arena.text(",").append(arena.hardline());
        let inner = arena.intersperse(formatted_items, sep);

        arena
            .text("[")
            .append(arena.hardline().append(inner).nest(2))
            .append(arena.hardline())
            .append(arena.text("]"))
    } else {
        // Use smart line breaking - will break if doesn't fit
        let sep = arena.text(",").append(arena.line());
        let inner = arena.intersperse(formatted_items, sep);

        arena
            .text("[")
            .append(arena.line_().append(inner).nest(2).group())
            .append(arena.line_())
            .append(arena.text("]"))
            .group()
    }
}

/// Format a term that appears inside a collection (Overlay, Seq, Choose brackets).
/// Pipe chains should NOT be wrapped in braces here - the brackets provide the grouping.
pub(super) fn format_term_in_collection<'a>(arena: &'a Arena<'a>, ctx: &FormatContext, term: &Term) -> DocBuilder<'a, Arena<'a>> {
    match term {
        Term::Op(Op::Compose { operations }) => {
            // Format compose WITHOUT braces when inside a collection
            format_compose_inner(arena, ctx, operations)
        }
        _ => format_term(arena, ctx, term),
    }
}

/// Check if a term is complex enough to warrant line breaking
pub(super) fn is_complex_term(term: &Term) -> bool {
    match term {
        Term::Op(op) => match op {
            // Pipe chains are complex
            Op::Compose { operations, .. } if operations.len() > 1 => true,
            // Nested collections are complex
            Op::Sequence { operations, .. } if operations.len() > 2 => true,
            Op::Overlay { operations, .. } if operations.len() > 2 => true,
            Op::Choose { operations } if operations.len() > 2 => true,
            Op::Repeat { operations, .. } if operations.len() > 1 => true,
            Op::ModulateBy { .. } => true,
            Op::Lambda { .. } => true,
            _ => false,
        },
        _ => false,
    }
}

pub(super) fn format_compose<'a>(arena: &'a Arena<'a>, ctx: &FormatContext, operations: &[Term]) -> DocBuilder<'a, Arena<'a>> {
    if operations.is_empty() {
        return arena.nil();
    }

    // NOTE: Braced overtone syntax detection will be handled in Phase 4 using FormatTree

    if operations.len() == 1 {
        return format_term(arena, ctx, &operations[0]);
    }

    // Format with braces: { first | second | third }
    let inner = format_compose_inner(arena, ctx, operations);

    arena
        .text("{")
        .append(arena.line().append(inner).nest(2).group())
        .append(arena.line())
        .append(arena.text("}"))
        .group()
}

/// Format a compose chain WITHOUT braces - just the pipe-separated items.
/// Used when formatting inside collections where brackets provide grouping.
pub(super) fn format_compose_inner<'a>(arena: &'a Arena<'a>, ctx: &FormatContext, operations: &[Term]) -> DocBuilder<'a, Arena<'a>> {
    if operations.is_empty() {
        return arena.nil();
    }

    // NOTE: Braced overtone syntax detection will be handled in Phase 4 using FormatTree

    if operations.len() == 1 {
        return format_term(arena, ctx, &operations[0]);
    }

    // Format as: first | second | third (no braces)
    let formatted: Vec<_> = operations.iter().map(|t| format_term(arena, ctx, t)).collect();

    // Separator: pipe with spaces
    let sep = arena.text(" | ");

    arena.intersperse(formatted, sep)
}
