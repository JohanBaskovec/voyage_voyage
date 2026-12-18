package fr.johanbaskovec.voyage.data

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.io.File
import java.nio.ByteBuffer

class VideoFilesTest {
    private fun mp4Box(kind: String, payload: ByteArray): ByteArray {
        val out = ByteArrayOutputStream()
        out.write(ByteBuffer.allocate(4).putInt(8 + payload.size).array())
        out.write(kind.toByteArray(Charsets.ISO_8859_1))
        out.write(payload)
        return out.toByteArray()
    }

    @Test
    fun stripMp4MetadataRemovesGpsAndTimestampsInPlace() {
        val file = File.createTempFile("voyage-video-test-", ".mp4")
        try {
            val mvhd = ByteArray(24)
            ByteBuffer.wrap(mvhd, 4, 4).putInt(0x12345678)
            ByteBuffer.wrap(mvhd, 8, 4).putInt(0x76543210)
            val gps = "\u0000\u0000\u0000\u0018\u00A9xyz+48.8566+002.3522/".toByteArray(Charsets.ISO_8859_1)
            val udta = mp4Box("udta", gps)
            val meta = mp4Box("meta", "Pixel 9 Pro".toByteArray(Charsets.ISO_8859_1))
            val moovBody = ByteArrayOutputStream().apply {
                write(mp4Box("mvhd", mvhd))
                write(udta)
                write(meta)
            }.toByteArray()
            val mp4 = ByteArrayOutputStream().apply {
                write(mp4Box("ftyp", "isom\u0000\u0000\u0002\u0000".toByteArray(Charsets.ISO_8859_1)))
                write(mp4Box("moov", moovBody))
                write(mp4Box("mdat", "video-frames-intact".toByteArray(Charsets.ISO_8859_1)))
            }.toByteArray()
            file.writeBytes(mp4)

            VideoFiles.stripMp4Metadata(file)

            val after = file.readBytes()
            val text = String(after, Charsets.ISO_8859_1)
            assertEquals(mp4.size, after.size)
            assertFalse(text.contains("+48.8566"))
            assertFalse(text.contains("Pixel 9 Pro"))
            assertTrue(text.contains("video-frames-intact"))
            assertTrue(text.contains("free"))
            val mvhdPos = text.indexOf("mvhd")
            assertTrue(mvhdPos >= 0)
            for (i in 8 until 16) {
                assertEquals(0.toByte(), after[mvhdPos + i])
            }
        } finally {
            file.delete()
        }
    }

    @Test
    fun stripMp4MetadataHandlesOverflowing64BitBox() {
        val file = File.createTempFile("voyage-video-ovf-", ".mp4")
        try {
            val mp4 = ByteArrayOutputStream().apply {
                write(mp4Box("ftyp", "isom\u0000\u0000\u0002\u0000".toByteArray(Charsets.ISO_8859_1)))
                write(ByteBuffer.allocate(4).putInt(1).array())
                write("udta".toByteArray(Charsets.ISO_8859_1))
                write(ByteBuffer.allocate(8).putLong(Long.MAX_VALUE).array())
                write("payload-unchanged".toByteArray(Charsets.ISO_8859_1))
            }.toByteArray()
            file.writeBytes(mp4)

            VideoFiles.stripMp4Metadata(file)

            org.junit.Assert.assertArrayEquals(mp4, file.readBytes())
        } finally {
            file.delete()
        }
    }
}
