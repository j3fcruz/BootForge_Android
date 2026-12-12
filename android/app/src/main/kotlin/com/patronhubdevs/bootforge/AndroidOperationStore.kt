package com.patronhubdevs.bootforge

import android.content.Context

/** SharedPreferences-backed store using synchronous commit(), so save() reports real durability. */
class PrefsOperationStore(context: Context) : OperationStore {
    private val prefs = context.applicationContext.getSharedPreferences("bootforge_operation", Context.MODE_PRIVATE)
    override fun load(): String? = prefs.getString(KEY, null)
    override fun save(json: String): Boolean = prefs.edit().putString(KEY, json).commit()
    override fun clear(): Boolean = prefs.edit().remove(KEY).commit()
    private companion object { const val KEY = "op" }
}

fun OperationRepository.init(context: Context) = install(PrefsOperationStore(context))
