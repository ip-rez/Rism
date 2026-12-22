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
                var done = false
                val until = System.currentTimeMillis() + timeoutSec * 1000L
                while (!(done || System.currentTimeMillis() > until)) { done = p.waitFor(500, TimeUnit.MILLISECONDS) }
                if (!done) { p.destroyForcibly(); rep("TIMEOUT after ${timeoutSec}s") }
                t1.join(); t2.join()
                File(out, "stdout-${args.hashCode()}.txt").writeText(so.toString())
                File(out, "stderr-${args.hashCode()}.txt").writeText(se.toString())
                // yt-dlp prints its progress and its ERRORS on stderr: keep the tail for the report.
                se.toString().lines().filter { it.isNotBlank() }.takeLast(40).forEach { rep("  | $it") }
                return if (done) p.exitValue() else -9
            }

            rep("== 0. python prefix =="); val cp = py(listOf("-c", "import sys;print('PREFIX',sys.prefix);print('PATH',sys.path)"), 60)
            rep("prefix exit=$cp")
            rep("== 1. python ==");      val c0 = py(listOf("-c", "import sys,ssl,hashlib,zlib,lzma,bz2,ctypes;print(sys.version);print('OPENSSL',ssl.OPENSSL_VERSION)"), 60)
            rep("python exit=$c0")
            rep("== 2. yt-dlp --version =="); val c1 = py(listOf(ytdlp.path, "--version"), 120); rep("yt-dlp version exit=$c1")
            rep("== 3. YouTube: real file ==")
            val yt = "https://www.youtube.com/watch?v=aqz-KE-bpKQ"
            val common = listOf(ytdlp.path, "--js-runtimes", "quickjs:${qjs.path}", "--no-playlist", "--no-progress", "--no-warnings")
            // 3a. List the formats. This alone proves the hard part on Android: the JS runtime
            //     solves YouTube's challenge, so the formats (and their stream URLs) come back.
            val cf = py(common + listOf("-F", "--", yt), 600); rep("youtube -F exit=$cf")
            // 3b. A REAL file. No ffmpeg ships in this spike, so a format that is already
            //     picture+sound in one is asked for; that needs no merge.
            val c2 = py(common + listOf("-f", "b[filesize<80M]/b", "-o", File(out, "yt.%(ext)s").path, "--", yt), 900)
            rep("youtube exit=$c2")
            // 3c. Video-only (the usual YouTube shape: picture and sound are separate tracks).
            //     This is what the real app will download through its own engine and mux itself.
            if (c2 != 0) {
                val c2b = py(common + listOf("-f", "bv*[filesize<40M]", "-o", File(out, "ytvideo.%(ext)s").path, "--", yt), 900)
                rep("youtube video-only exit=$c2b")
                val c2c = py(common + listOf("-f", "ba", "-o", File(out, "ytaudio.%(ext)s").path, "--", yt), 600)
                rep("youtube audio-only exit=$c2c")
            }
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
                val head = f.inputStream().use { s -> ByteArray(16).also { s.read(it) }.joinToString("") { b -> "%02x".format((b.toInt() and 0xff)) } }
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
                if (e.isDirectory) {
                    f.mkdirs()
                } else {
                    f.parentFile?.mkdirs()
                    z.getInputStream(e).use { i -> FileOutputStream(f).use { s -> i.copyTo(s) } }
                    // Everything under bin/ and lib/ is executable for owner/group (Termux layout).
                    if (e.name.startsWith("usr/bin/") || e.name.endsWith(".so")) f.setExecutable(true, false)
                }
            }
            rep("extracted ${entries.size} entries")
        }
        // Symlinks live in a manifest (Android's ZipEntry carries no file-type attributes).
        val manifest = File(to, "usr/.rism-links.txt")
        if (manifest.isFile) {
            var made = 0
            manifest.readLines().filter { it.contains('\t') }.forEach { line ->
                val name = line.substringBefore('\t'); val target = line.substringAfter('\t')
                val link = File(to, name)
                link.parentFile?.mkdirs()
                if (!link.exists()) {
                    runCatching { java.nio.file.Files.createSymbolicLink(link.toPath(), java.nio.file.Paths.get(target)) }
                        // Some file systems refuse symlinks: then the link is a real copy of its target.
                        .onFailure { File(link.parentFile, target).takeIf { it.isFile }?.let { t -> link.delete(); t.inputStream().use { i -> FileOutputStream(link).use { s -> i.copyTo(s) } } } }
                    made++
                }
            }
            rep("symlinks: $made")
        }
    }
}
