package app.rism.spike

import android.os.Bundle
import android.util.Log
import java.io.File
import java.io.FileOutputStream
import java.util.concurrent.TimeUnit
import java.util.zip.ZipFile

/**
 * Proof spike (throwaway). Runs the OFFICIAL yt-dlp zipimport under a Termux-built CPython from
 * inside an Android app process, with the OFFICIAL QuickJS-ng qjs binary as the JS runtime.
 * It extracts the archive pack.sh put in jniLibs, then spawns `libpython3.14.so` exactly the way
 * the real Rism wrapper will. Results: /sdcard/Android/data/app.rism.spike/files/proof/proof.log
 */
class MainActivity : android.app.Activity() {
    private val tag = "RismSpike"
    private lateinit var logFile: File

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        logFile = File(getExternalFilesDir(null), "proof.log")
        Thread { run() }.start()
    }

    private fun rep(s: String) { Log.i(tag, s); logFile.appendText(s + "\n") }

    private fun run() {
        val out = File(getExternalFilesDir(null), "proof").apply { mkdirs() }
        try {
            val home = File(filesDir, "python")
            if (!File(home, "usr/bin/yt-dlp").exists()) {
                rep("extracting…")
                extract(File(applicationInfo.nativeLibraryDir, "librism_python.zip.so"), home)
            }
            val usr = File(home, "usr")
            val py = File(usr, "lib/libpython3.14.so")
            val qjs = File(usr, "bin/qjs")
            val ytdlp = File(usr, "bin/yt-dlp")
            qjs.setExecutable(true, false); ytdlp.setExecutable(true, false)
            File(usr, "etc/tls/cert.pem").takeIf { it.exists() }?.let { rep("CA bundle: ${it.length()} bytes") }
            rep("layout: python=${py.exists()} qjs=${qjs.exists()} ytdlp=${ytdlp.exists()} arch=${android.os.Build.SUPPORTED_ABIS[0]}")

            val env = mapOf(
                "HOME" to home.path, "TMPDIR" to cacheDir.path,
                "PYTHONHOME" to usr.path, "PYTHONPATH" to "", "PYTHONUTF8" to "1", "PYTHONIOENCODING" to "utf-8",
                "LD_LIBRARY_PATH" to File(usr, "lib").path, "SSL_CERT_FILE" to File(usr, "etc/tls/cert.pem").path,
                "PATH" to File(usr, "bin").path, "TERM" to "dumb",
            )
            fun py(args: List<String>, timeoutSec: Long): Int {
                val cmd = listOf(py.path) + args
                rep("\$ ${cmd.joinToString(" ")}")
                val pb = ProcessBuilder(cmd).directory(out)
                pb.environment().clear(); pb.environment().putAll(env)
                val p = pb.start()
                val so = StringBuilder(); val se = StringBuilder()
                val t1 = Thread { p.inputStream.bufferedReader().forEachLine { so.append(it).append('\n'); Log.i(tag, "[out] $it") } }
                val t2 = Thread { p.errorStream.bufferedReader().forEachLine { se.append(it).append('\n'); Log.i(tag, "[err] $it") } }
                t1.start(); t2.start()
                val done = p.waitFor(timeoutSec, TimeUnit.SECONDS)
                if (!done) { p.destroyForcibly(); rep("TIMEOUT after ${timeoutSec}s") }
                t1.join(); t2.join()
                File(out, "stdout-${args.hashCode()}.txt").writeText(so.toString())
                File(out, "stderr-${args.hashCode()}.txt").writeText(se.toString())
                // yt-dlp prints its progress and its ERRORS on stderr: keep the tail for the report.
                se.toString().lines().filter { it.isNotBlank() }.takeLast(40).forEach { rep("  | $it") }
                return if (done) p.exitValue() else -9
            }

            rep("== 1. python ==");      val c0 = py(listOf("-c", "import sys,ssl,hashlib,zlib,lzma,bz2,ctypes,sqlite3;print(sys.version);print('OPENSSL',ssl.OPENSSL_VERSION)"), 60)
            rep("python exit=$c0")
            rep("== 2. yt-dlp --version =="); val c1 = py(listOf(ytdlp.path, "--version"), 120); rep("yt-dlp version exit=$c1")
            rep("== 3. YouTube: real file ==")
            val yt = "https://www.youtube.com/watch?v=aqz-KE-bpKQ"
            // The proof needs a REAL media file, not a format list: ask for the smallest video that
            // still has both picture and sound (yt-dlp merges with its own ffmpeg OR picks a muxed
            // format). No ffmpeg ships in this spike, so prefer a pre-muxed format; fall back to a
            // video-only one so the JS/PO-token path is still proven.
            val c2 = py(listOf(ytdlp.path, "--js-runtimes", "quickjs:${qjs.path}", "--no-playlist", "--no-progress", "--no-warnings",
                "-f", "b[filesize<60M]/bv*[filesize<40M]/b", "-S", "size", "--merge-output-format", "mp4",
                "-o", File(out, "yt.%(ext)s").path, "--", yt), 900)
            rep("youtube exit=$c2")
            rep("== 4. Instagram: real file ==")
            // Instagram is best-effort without cookies (research): try several PUBLIC posts in turn,
            // stop at the first real file, and keep every attempt's reason in the report.
            val igLinks = listOf(
                "https://www.instagram.com/reel/C0D7lS6tYjA/",
                "https://www.instagram.com/nasa/reel/DDRxYtGxyQe/",
                "https://www.instagram.com/p/C0D7lS6tYjA/",
            )
            var igOk = false
            for ((i, ig) in igLinks.withIndex()) {
                val c3 = py(listOf(ytdlp.path, "--js-runtimes", "quickjs:${qjs.path}", "--no-progress", "--no-warnings",
                    "-o", File(out, "ig${i}.%(ext)s").path, "--", ig), 600)
                rep("instagram[$i] exit=$c3 url=$ig")
                if (c3 == 0) { igOk = true; break }
            }
            rep("instagram overall=${if (igOk) "OK" else "NO FILE"}")
            out.listFiles()?.filter { it.isFile && !it.name.endsWith(".txt") }?.sortedBy { it.name }?.forEach { f ->
                val head = f.inputStream().use { s -> s.readNBytes(16).joinToString("") { b -> "%02x".format(b) } }
                rep("FILE ${f.name} ${f.length()} bytes head=$head")
            }
        } catch (t: Throwable) {
            rep("EXCEPTION $t"); Log.e(tag, "spike failed", t)
        } finally {
            rep("DONE")
        }
    }

    private fun extract(zip: File, to: File) {
        ZipFile(zip).use { z ->
            val entries = z.entries().toList()
            for (e in entries) {
                val f = File(to, e.name)
                if (e.isDirectory) { f.mkdirs(); continue }
                f.parentFile?.mkdirs()
                val mode = e.externalAttr ushr 16
                if (mode and 0o170000 == 0o120000) {
                    // A symlink entry: its body is the link text (relative to the link's folder).
                    val target = z.getInputStream(e).readBytes().decodeToString()
                    if (!f.exists()) runCatching { java.nio.file.Files.createSymbolicLink(f.toPath(), java.nio.file.Paths.get(target)) }
                        .onFailure { FileOutputStream(f).use { s -> s.write(target.toByteArray()) } }
                } else {
                    z.getInputStream(e).use { i -> FileOutputStream(f).use { s -> i.copyTo(s) } }
                    if (mode and 0o111 != 0) f.setExecutable(true, false)
                }
            }
            rep("extracted ${entries.size} entries")
        }
    }
}
