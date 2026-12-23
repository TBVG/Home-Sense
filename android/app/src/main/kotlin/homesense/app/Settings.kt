// SPDX-License-Identifier: AGPL-3.0-or-later
package homesense.app

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/** The pairing code, encrypted with a key that never leaves the Android Keystore. */
class Settings(context: Context) {
    private val prefs = context.getSharedPreferences("sensor", Context.MODE_PRIVATE)

    private fun key(): SecretKey {
        val ks = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (ks.getKey("code", null) as? SecretKey)?.let { return it }
        val g = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
        g.init(KeyGenParameterSpec.Builder("code", KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM).setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE).build())
        return g.generateKey()
    }

    var code: String?
        get() = runCatching {
            val b = Base64.decode(prefs.getString("code", null)!!, Base64.NO_WRAP)
            val c = Cipher.getInstance("AES/GCM/NoPadding")
            c.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, b, 0, 12))
            String(c.doFinal(b, 12, b.size - 12))
        }.getOrNull()
        set(value) {
            val c = Cipher.getInstance("AES/GCM/NoPadding").apply { init(Cipher.ENCRYPT_MODE, key()) }
            val b = c.iv + c.doFinal(value!!.toByteArray())
            prefs.edit().putString("code", Base64.encodeToString(b, Base64.NO_WRAP)).apply()
        }

    var name: String
        get() = prefs.getString("name", null) ?: android.os.Build.MODEL
        set(value) = prefs.edit().putString("name", value).apply()
}
