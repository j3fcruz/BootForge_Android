package com.patronhubdevs.bootforge

/**
 * Licence facts about BootForge's own code, shown in About > Open Source Licenses. [MIT_TEXT] must stay identical to
 * the LICENSE file at the project root; scripts/check-licenses.sh enforces that.
 */
object OpenSourceLicenses {
    const val SPDX_ID = "MIT"
    const val HOLDER = "PatronHubDevs IT Services"
    const val YEAR = 2026
    const val COPYRIGHT_LINE = "Copyright (c) $YEAR $HOLDER"

    /** What the licence does and does not cover. It must never claim more than has been checked. */
    const val SCOPE_STATEMENT =
        "BootForge's own source code is released under the MIT License. Third-party libraries keep their own licences " +
            "and copyright notices, listed below; BootForge does not change them. The application as a whole is not " +
            "declared MIT-licensed: the name, logo and launcher icon have not been checked for provenance, and the " +
            "Android library licences have not been read from their published artifacts."

    val MIT_TEXT: String = """MIT License

$COPYRIGHT_LINE

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
"""
}
