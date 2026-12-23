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
            // Android 10+ only lets an app exec() files that live in its own nativeLibraryDir.
            // The executables are shipped there under .so names; the data is extracted to filesDir.
            val native = File(applicationInfo.nativeLibraryDir)
            val pyExe = File(native, "librism_python.so")
            val qjsExe = File(native, "librism_qjs.so")
            val ytExe = File(native, "librism_ytdlp.so")
            val home = File(filesDir, "python")
            if (!File(home, "usr/lib/python3.14/encodings/__init__.py").exists()) {
                rep("extracting…")
                extract(File(native, "librism_pydata.zip.so"), home)
            }
            val usr = File(home, "usr")
            for (f in listOf(pyExe, qjsExe, ytExe)) f.setExecutable(true, false)
            File(usr, "etc/tls/cert.pem").takeIf { it.exists() }?.let { rep("CA bundle: ${it.length()} bytes") }
            rep("layout: python=${pyExe.exists()}(${pyExe.length()}B) qjs=${qjsExe.exists()}(${qjsExe.length()}B) ytdlp=${ytExe.exists()}(${ytExe.length()}B) arch=${android.os.Build.SUPPORTED_ABIS[0]}")
            rep("targetSdk=${applicationInfo.targetSdkVersion} nativeDir=${native.path}")

            // Python reads its stdlib from the extracted tree; the interpreter itself is the
            // jniLibs file. LD_LIBRARY_PATH carries the support libraries Termux's build links to.
            val env = mutableMapOf(
                "HOME" to home.path, "TMPDIR" to cacheDir.path,
                "PYTHONHOME" to usr.path, "PYTHONPATH" to "", "PYTHONUTF8" to "1", "PYTHONIOENCODING" to "utf-8",
                "LD_LIBRARY_PATH" to File(usr, "lib").path, "SSL_CERT_FILE" to File(usr, "etc/tls/cert.pem").path,
                "PATH" to native.path, "TERM" to "dumb",
            )
            fun spawn(cmd: List<String>, timeoutSec: Long, cwd: File = out): Int {
                rep("\$ ${cmd.joinToString(" ")}")
                val pb = ProcessBuilder(cmd).directory(cwd)
                pb.environment().clear(); pb.environment().putAll(env)
                val p = try { pb.start() } catch (t: Throwable) { rep("  ! could not start: $t"); return -13 }
                val so = StringBuilder(); val se = StringBuilder()
                val t1 = Thread { p.inputStream.bufferedReader().forEachLine { so.append(it).append('\n') } }
                val t2 = Thread { p.errorStream.bufferedReader().forEachLine { se.append(it).append('\n') } }
                t1.start(); t2.start()
                var done = false
                val until = System.currentTimeMillis() + timeoutSec * 1000L
                while (!(done || System.currentTimeMillis() > until)) { done = p.waitFor(500, TimeUnit.MILLISECONDS) }
                if (!done) { p.destroyForcibly(); rep("  ! TIMEOUT after ${timeoutSec}s") }
                t1.join(); t2.join()
                File(out, "stdout-${cmd.hashCode()}.txt").writeText(so.toString())
                File(out, "stderr-${cmd.hashCode()}.txt").writeText(se.toString())
                se.toString().lines().filter { it.isNotBlank() }.takeLast(40).forEach { rep("  | $it") }
                // The first lines of stdout too: a JS runtime is detected from exactly this.
                so.toString().lines().filter { it.isNotBlank() }.take(6).forEach { rep("  > $it") }
                return if (done) p.exitValue() else -9
            }
            val probe = listOf("-c", "import sys;print('PREFIX',sys.prefix);print('PATH',sys.path)")
            fun py(args: List<String>, timeoutSec: Long): Int = spawn(listOf(pyExe.path) + args, timeoutSec)

            rep("== 1. python (strategy A: PYTHONHOME = extracted usr) ==")
            var c = py(probe, 60); rep("A exit=$c")
            if (c != 0) {
                rep("== 1b. strategy B: no PYTHONHOME, PYTHONPATH only ==")
                env.remove("PYTHONHOME")
                c = py(probe, 60); rep("B exit=$c")
            }
            if (c != 0) {
                rep("== 1c. strategy C: -E (ignore PYTHON* env), -S (no site) ==")
                c = py(listOf("-E", "-S") + probe, 60); rep("C exit=$c")
            }
            if (c != 0) {
                rep("== 1d. strategy D: -I (isolated) ==")
                c = py(listOf("-I") + probe, 60); rep("D exit=$c")
            }
            if (c != 0) {
                rep("== 1e. strategy E: does the loader find libpython's own deps? (ldd-style probe) ==")
                rep("  libandroid-support in data lib: ${File(usr, "lib/libandroid-support.so").exists()}")
                rep("  same dir as the exe has: ${native.listFiles()?.map { it.name }?.sorted()?.take(12)}")
            }
            if (c == 0) {
                rep("== 2. python modules ==")
                val m = py(listOf("-c", "import sys,ssl,hashlib,zlib,lzma,bz2,ctypes;print(sys.version);print('OPENSSL',ssl.OPENSSL_VERSION)"), 60)
                rep("modules exit=$m")
                rep("== 3. yt-dlp --version ==")
                val v = spawn(listOf(pyExe.path, ytExe.path, "--version"), 180); rep("yt-dlp version exit=$v")
                rep("== 3b. QuickJS on this device (why yt-dlp says 'quickjs (unavailable)') ==")
                // yt-dlp runs `<qjs> --help` and reads stdout+stderr; an empty output means
                // "unavailable". Measure exactly that, from the app, with the same environment.
                val h = spawn(listOf(qjsExe.path, "--help"), 60); rep("qjs --help exit=$h")
                val v2 = spawn(listOf(qjsExe.path, "--version"), 60); rep("qjs --version exit=$v2")
                val e = spawn(listOf(qjsExe.path, "-e", "print(1+1)"), 60); rep("qjs -e print(1+1) exit=$e")
                // The same with an EMPTY environment (in case LD_LIBRARY_PATH or TERM matters for a static musl binary).
                val saved = env.toMap()
                env.clear(); env.putAll(mapOf("PATH" to native.path, "TMPDIR" to cacheDir.path))
                val h2 = spawn(listOf(qjsExe.path, "--help"), 60); rep("qjs --help (clean env) exit=$h2")
                env.clear(); env.putAll(saved)
                // What does the kernel/loader say when it is run through /system/bin/sh? (dlerror text)
                val sh = spawn(listOf("/system/bin/sh", "-c", "\"${qjsExe.path}\" --help; echo sh-exit=\$?"), 60); rep("via sh exit=$sh")
                File(out, "qjs-head.txt").writeText(qjsExe.inputStream().use { i -> ByteArray(64).also { i.read(it) }.joinToString("") { b -> "%02x".format((b.toInt() and 0xff)) } })
                rep("qjs canExecute=${qjsExe.canExecute()} canRead=${qjsExe.canRead()} length=${qjsExe.length()}")
                rep("== 4. YouTube ==")
                val yt = "https://www.youtube.com/watch?v=aqz-KE-bpKQ"
                // yt-dlp is a Python script (a zip that is also a script): the interpreter runs it.
                val common = listOf(pyExe.path, ytExe.path, "--js-runtimes", "quickjs:${qjsExe.path}", "--no-playlist", "--no-progress", "--no-warnings", "--verbose")
                val cf = spawn(common + listOf("-F", "--", yt), 900); rep("youtube -F exit=$cf")
                val c2 = spawn(common + listOf("-f", "b[filesize<80M]/b", "-o", File(out, "yt.%(ext)s").path, "--", yt), 1200)
                rep("youtube exit=$c2")
                if (c2 != 0) {
                    val c2b = spawn(common + listOf("-f", "bv*[filesize<40M]", "-o", File(out, "ytvideo.%(ext)s").path, "--", yt), 900); rep("youtube video-only exit=$c2b")
                    val c2c = spawn(common + listOf("-f", "ba", "-o", File(out, "ytaudio.%(ext)s").path, "--", yt), 600); rep("youtube audio-only exit=$c2c")
                }
                rep("== 5. Instagram ==")
                val igLinks = listOf(
                    "https://www.instagram.com/reel/C0D7lS6tYjA/",
                    "https://www.instagram.com/nasa/reel/DDRxYtGxyQe/",
                    "https://www.instagram.com/p/C0D7lS6tYjA/",
                )
                var igOk = false
                for ((i, ig) in igLinks.withIndex()) {
                    val c3 = spawn(listOf(pyExe.path, ytExe.path, "--js-runtimes", "quickjs:${qjsExe.path}", "--no-progress", "--no-warnings",
                        "-o", File(out, "ig${i}.%(ext)s").path, "--", ig), 600)
                    rep("instagram[$i] exit=$c3 url=$ig")
                    if (c3 == 0) { igOk = true; break }
                }
                rep("instagram overall=${if (igOk) "OK" else "NO FILE"}")
            }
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
