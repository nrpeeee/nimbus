package dev.nimbus.media.tv.ui.screens

import dev.nimbus.media.tv.core.CatalogRow
import java.util.Collections

fun homeRowKey(row: CatalogRow): String = "${row.providerId}/${row.mediaType}/${row.catalogId}"

data class HomeLayout(
    val all: List<CatalogRow>,
    val shown: List<CatalogRow>,
    val hidden: List<CatalogRow>,
)

/** Put rows in the saved order and split off hidden ones; new rows stay at their natural position. */
fun arrangeHomeRows(rows: List<CatalogRow>, order: List<String>, hidden: List<String>): HomeLayout {
    val position = order.withIndex().associate { it.value to it.index }
    val ordered = rows
        .distinctBy(::homeRowKey)
        .mapIndexed { i, row -> row to (position[homeRowKey(row)] ?: (order.size + i)) }
        .sortedBy { it.second }
        .map { it.first }
    val gone = hidden.toSet()
    return HomeLayout(
        all = ordered,
        shown = ordered.filter { homeRowKey(it) !in gone },
        hidden = ordered.filter { homeRowKey(it) in gone },
    )
}

fun moveHomeRow(keys: List<String>, key: String, by: Int): List<String> {
    val i = keys.indexOf(key)
    val j = i + by
    if (i < 0 || j < 0 || j >= keys.size) return keys
    return keys.toMutableList().apply { Collections.swap(this, i, j) }
}