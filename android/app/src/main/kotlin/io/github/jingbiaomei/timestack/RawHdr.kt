package io.github.jingbiaomei.timestack

internal val StackInput.isRaw get() = name.endsWith(".arw", true) || name.endsWith(".dng", true)
internal val StackSpec.rawHdr get() = mode == "hdr" && inputs.any { it.isRaw }

/** The file picker has to accept files with a generic MIME type for some camera cards. */
internal fun hdrInputError(inputs: List<StackInput>): Int? {
    val raw = inputs.count { it.isRaw }
    return when {
        inputs.any { !it.isRaw && !it.name.endsWith(".jpg", true) && !it.name.endsWith(".jpeg", true) } -> R.string.hdr_file_types
        raw in 1 until inputs.size -> R.string.hdr_mixed
        else -> null
    }
}

internal fun StackSpec.engineMode() = when {
    !rawHdr -> mode
    format == "dng" -> "raw-dng"
    else -> "raw-hdr"
}
