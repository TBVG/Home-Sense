// SPDX-License-Identifier: AGPL-3.0-or-later
// Desktop JVM harness for the Android core. See android/interop/run.sh.
import homesense.core.*

private const val CODE = "01234-56789-ABCDE-FGHJK"

private fun hex(b: ByteArray) = b.joinToString("") { "%02x".format(it) }
private fun show(r: Report?) {
    if (r == null) { println("cannot open"); kotlin.system.exitProcess(1) }
    println("device=%016x\nsent_ms=%d\nname=%s".format(r.device, r.sentMs, r.name))
    r.links.forEach { println("link=%016x,%d,%d".format(it.router, it.level, it.rssi)) }
    r.noisy.forEach { println("noisy=%016x".format(it)) }
}

fun main(args: Array<String>) {
    val keys = Keys.fromCode(CODE)!!
    when (args.firstOrNull()) {
        "open" -> show(Report.open(keys, args[1].chunked(2).map { it.toInt(16).toByte() }.toByteArray()))
        "seal" -> println(hex(Report(-2, 1_700_000_000_000, "Kotlin ✓", listOf(LinkReport(keys.routerId("aa:bb:cc:dd:ee:f0"), 255, -30)), listOf(-1L)).seal(keys)))
        "ids" -> listOf("aa:bb:cc:dd:ee:f0", "12:34:56:78:9A:BC").forEach { println("router=$it,%016x".format(keys.routerId(it))) }
        "send" -> java.net.DatagramSocket().use { s ->
            val p = Report(5, System.currentTimeMillis(), "Kotlin over UDP", emptyList(), emptyList()).seal(keys)
            s.send(java.net.DatagramPacket(p, p.size, java.net.InetAddress.getLoopbackAddress(), args[1].toInt()))
        }
        // stdin lines "scan" or "<bssid> <rssi> <stamp>"
        "weights" -> {
            val st = LiveStore()
            generateSequence(::readLine).forEach { line ->
                if (line == "scan") st.beginScan() else line.split(" ").let { st.add(it[0], it[1].toInt(), it[2].toLong()) }
            }
            st.linkWeights(args[1].toLong()).toSortedMap().forEach { println("%s %d".format(it.key, Math.round(it.value * 255f))) }
        }
        // join a real team: node <port> <peer-port> <seconds>, with a made-up series in which one router is disturbed
        "node" -> Node(CODE, "phone-core", args[1].toInt(), listOf(java.net.InetSocketAddress("127.0.0.1", args[2].toInt())), false).use { n ->
            val st = LiveStore()
            val start = System.currentTimeMillis()
            var last = ""
            while (System.currentTimeMillis() - start < args[3].toLong() * 1000) {
                val now = System.currentTimeMillis()
                st.aps.clear(); st.beginScan()
                for (k in 0 until 24) for (i in 0 until 3) {
                    val swing = if (k >= 20 && i == 1) 7 else 1
                    st.add("02:00:00:00:0$i:00", -50 + if (k % 2 == 0) 0 else swing, now - (23 - k) * 10_000L)
                }
                val s = n.tick(st, now, true)
                val line = "peers=${s.peers} verdict=${s.team.verdict} disturbed=${s.team.disturbed}/${s.team.links}"
                if (line != last) { println(line); last = line }
                Thread.sleep(500)
            }
        }
        else -> error("unknown mode")
    }
}
