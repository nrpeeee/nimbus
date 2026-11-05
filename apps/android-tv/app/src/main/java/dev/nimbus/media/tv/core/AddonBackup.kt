package dev.nimbus.media.tv.core

import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put

data class AddonBackupEntry(val url: String, val enabled: Boolean)

/** The same `nimbus-addons` JSON the desktop Add-ons page writes and reads. */
object AddonBackup {
    const val FORMAT = "nimbus-addons"
    private const val MAX_ENTRIES = 200
    private const val MAX_URL_LENGTH = 2048
    private val installable = Regex("^(https?|stremio)://\\S+$", RegexOption.IGNORE_CASE)
    private val prettyJson = Json { prettyPrint = true }

    fun build(providers: List<ProviderInfo>): String {
        val addons = providers.map { provider ->
            buildJsonObject {
                put("url", provider.manifestUrl)
                put("enabled", provider.enabled)
            }
        }
        val root = buildJsonObject {
            put("format", FORMAT)
            put("version", 1)
            put("addons", JsonArray(addons))
        }
        return prettyJson.encodeToString(JsonElement.serializer(), root)
    }

    fun parse(raw: String): Result<List<AddonBackupEntry>> {
        val text = raw.trim()
        if (text.isEmpty()) return failure("Paste a backup first.")
        val items = if (text.startsWith("{") || text.startsWith("[")) {
            val root = try {
                Json.parseToJsonElement(text)
            } catch (_: Exception) {
                return failure("That doesn't look like a complete backup (it isn't valid JSON).")
            }
            when (root) {
                is JsonArray -> root.toList()
                is JsonObject -> {
                    if ((root["format"] as? JsonPrimitive)?.contentOrNull != FORMAT) {
                        return failure("That isn't a Nimbus add-on backup.")
                    }
                    (root["addons"] as? JsonArray)?.toList() ?: return failure("That backup has no add-on list.")
                }
                else -> return failure("That isn't a Nimbus add-on backup.")
            }
        } else {
            text.lineSequence().map { it.trim() }.filter { it.isNotEmpty() }.map(::JsonPrimitive).toList()
        }
        if (items.size > MAX_ENTRIES) return failure("That backup lists ${items.size} add-ons; the limit is $MAX_ENTRIES.")

        val seen = mutableSetOf<String>()
        val entries = mutableListOf<AddonBackupEntry>()
        for (item in items) {
            val url = when (item) {
                is JsonPrimitive -> item.contentOrNull
                is JsonObject -> (item["url"] as? JsonPrimitive)?.contentOrNull
                else -> null
            }?.trim()
            if (url.isNullOrEmpty() || url.length > MAX_URL_LENGTH || !installable.matches(url) || !seen.add(url)) continue
            val enabled = (item as? JsonObject)?.get("enabled")?.let { (it as? JsonPrimitive)?.booleanOrNull } != false
            entries += AddonBackupEntry(url, enabled)
        }
        if (entries.isEmpty()) return failure("No add-on links were found in that backup.")
        return Result.success(entries)
    }

    private fun failure(message: String): Result<List<AddonBackupEntry>> =
        Result.failure(IllegalArgumentException(message))
}