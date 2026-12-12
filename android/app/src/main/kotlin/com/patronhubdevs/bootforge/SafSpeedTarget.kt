package com.patronhubdevs.bootforge

import android.content.ContentResolver
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.provider.DocumentsContract
import android.system.Os
import java.io.FileOutputStream
import java.io.IOException

/**
 * The write-speed test's storage: one new file in a folder the person chose with the system folder picker
 * (Storage Access Framework). BootForge can only reach what the person picked.
 *
 * The file is created with a unique name and written through the descriptor of that new document only.
 * No existing document is opened, replaced or listed.
 */
class SafSpeedTarget(
    private val resolver: ContentResolver,
    private val treeUri: Uri,
) : SpeedTarget {
    private val name = "bootforge-speedtest-" + java.lang.Long.toHexString(System.nanoTime()) + ".tmp"
    private var doc: Uri? = null
    private var pfd: ParcelFileDescriptor? = null

    private fun ensureOpen() {
        if (pfd != null) return
        val parent = DocumentsContract.buildDocumentUriUsingTree(treeUri, DocumentsContract.getTreeDocumentId(treeUri))
        val created = DocumentsContract.createDocument(resolver, parent, "application/octet-stream", name)
            ?: throw IOException("The drive did not allow a file to be created in this folder. Choose another folder, or check that the drive is not read-only.")
        doc = created
        pfd = resolver.openFileDescriptor(created, "w")
            ?: throw IOException("The new test file could not be opened for writing.")
    }

    override fun freeBytes(): Long? {
        ensureOpen()
        return runCatching {
            val st = Os.fstatvfs(pfd!!.fileDescriptor)
            st.f_bavail * st.f_frsize
        }.getOrNull()
    }

    override fun create(): SpeedSink {
        ensureOpen()
        val p = pfd!!
        val out = FileOutputStream(p.fileDescriptor)
        return object : SpeedSink {
            override fun write(buf: ByteArray, off: Int, len: Int) = out.write(buf, off, len)
            override fun sync() { out.flush(); p.fileDescriptor.sync() }
            override fun close() { runCatching { out.flush() }; runCatching { p.close() }; pfd = null }
        }
    }

    override fun delete(): Boolean {
        runCatching { pfd?.close() }
        pfd = null
        val d = doc ?: return true
        val ok = runCatching { DocumentsContract.deleteDocument(resolver, d) }.getOrDefault(false)
        if (ok) doc = null
        return ok
    }
}
