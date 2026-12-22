package dev.nimbus.media.tv.ui.screens

import java.util.Collections

fun moveHomeRow(keys: List<String>, key: String, by: Int): List<String> {
    val i = keys.indexOf(key)
    val j = i + by
    if (i < 0 || j < 0 || j >= keys.size) return keys
    return keys.toMutableList().apply { Collections.swap(this, i, j) }
}
