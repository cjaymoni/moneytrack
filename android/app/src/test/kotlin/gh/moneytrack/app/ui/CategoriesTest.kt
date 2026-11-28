package gh.moneytrack.app.ui

import kotlin.test.Test
import kotlin.test.assertEquals
import uniffi.mt_ffi.CategoryDto
import uniffi.mt_ffi.CategoryKind
import uniffi.mt_ffi.Direction
import uniffi.mt_ffi.SyncMetaDto

class CategoriesTest {
    private val sync = SyncMetaDto(
        createdAt = "2026-11-28T09:00:00Z",
        updatedAt = "2026-11-28T09:00:00Z",
        deletedAt = null,
        deviceId = "00000000-0000-0000-0000-000000000001",
    )

    private fun category(id: String, kind: CategoryKind = CategoryKind.EXPENSE, parentId: String? = null) =
        CategoryDto(
            id = id,
            name = id.replaceFirstChar { it.uppercase() },
            parentId = parentId,
            kind = kind,
            icon = null,
            isSystem = false,
            sortOrder = 0,
            sync = sync,
        )

    @Test
    fun `money out is filed under spending and money in under income`() {
        assertEquals(CategoryKind.EXPENSE, kindFor(Direction.OUT))
        assertEquals(CategoryKind.INCOME, kindFor(Direction.IN))
    }

    @Test
    fun `each root is followed by its children, and the other kind is left out`() {
        val all = listOf(
            category("food"),
            category("transport"),
            category("salary", CategoryKind.INCOME),
            category("trotro", parentId = "transport"),
            category("market", parentId = "food"),
        )

        assertEquals(
            listOf("food", "market", "transport", "trotro"),
            ordered(all, CategoryKind.EXPENSE).map { it.id },
        )
        assertEquals(listOf("salary"), ordered(all, CategoryKind.INCOME).map { it.id })
    }

    @Test
    fun `a child whose parent has gone still shows, at the end`() {
        val all = listOf(category("orphan", parentId = "deleted"), category("food"))

        assertEquals(listOf("food", "orphan"), ordered(all, CategoryKind.EXPENSE).map { it.id })
    }

    @Test
    fun `a child carries its parent's name`() {
        val transport = category("transport")
        val trotro = category("trotro", parentId = "transport")
        val byId = listOf(transport, trotro).associateBy { it.id }

        assertEquals("Transport · Trotro", fullName(trotro, byId))
        assertEquals("Transport", fullName(transport, byId))
        assertEquals("Trotro", fullName(trotro, emptyMap()))
    }
}
