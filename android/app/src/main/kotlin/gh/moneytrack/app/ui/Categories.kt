package gh.moneytrack.app.ui

import uniffi.mt_ffi.CategoryDto
import uniffi.mt_ffi.CategoryKind
import uniffi.mt_ffi.Direction

// The Kotlin twin of `web/src/ui/CategoryPicker.tsx`'s helpers: both clients have to list
// and name categories the same way, or a person moving between them finds things moved.

/** Money out is filed under spending, money in under income. */
fun kindFor(direction: Direction): CategoryKind = when (direction) {
    Direction.OUT -> CategoryKind.EXPENSE
    Direction.IN -> CategoryKind.INCOME
}

/**
 * The categories of one kind in the order a person should see them: each root in its own
 * order, followed by its children. A child whose parent has gone — deleted, or of the
 * other kind — still shows, at the end, rather than vanishing.
 */
fun ordered(categories: List<CategoryDto>, kind: CategoryKind): List<CategoryDto> {
    val ofKind = categories.filter { it.kind == kind }
    val childrenOf = ofKind.filter { it.parentId != null }.groupBy { it.parentId }
    val placed = mutableSetOf<String>()
    val out = mutableListOf<CategoryDto>()
    for (root in ofKind.filter { it.parentId == null }) {
        out += root
        placed += root.id
        childrenOf[root.id].orEmpty().forEach { child ->
            out += child
            placed += child.id
        }
    }
    return out + ofKind.filter { it.id !in placed }
}

/** A category's name as a chip shows it: a child carries its parent's name before it. */
fun fullName(category: CategoryDto, byId: Map<String, CategoryDto>): String {
    val parent = category.parentId?.let(byId::get)
    return if (parent == null) category.name else "${parent.name} · ${category.name}"
}
