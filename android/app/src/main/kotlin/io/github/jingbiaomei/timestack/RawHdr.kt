package io.github.jingbiaomei.timestack

/** The kinds of stack that develop raw files. */
internal val rawKinds = setOf("hdr", NIGHT)

internal fun rawPhoto(name: String) = name.substringAfterLast('.', "").lowercase() in
    setOf("arw", "sr2", "nef", "nrw", "dng", "cr2", "pef", "srw", "3fr", "erf", "iiq")

internal val StackInput.isRaw get() = rawPhoto(name)
internal val StackSpec.rawHdr get() = mode == "hdr" && inputs.any { it.isRaw }

/** The file picker offers every file, as some camera cards give raw files no type of their own. */
internal fun fileTypeError(inputs: List<StackInput>): Int? {
    val raw = inputs.count { it.isRaw }
    val jpeg = inputs.count { it.name.endsWith(".jpg", true) || it.name.endsWith(".jpeg", true) }
    return if (raw + jpeg != inputs.size || (raw > 0 && jpeg > 0)) R.string.file_types else null
}

internal fun StackSpec.engineMode() = when {
    !rawHdr -> mode
    format == "dng" -> "raw-dng"
    else -> "raw-hdr"
}
