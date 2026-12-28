package io.github.nativeview.biometrics

import io.github.nativeview.hybrid.*
import android.app.KeyguardManager
import android.content.pm.PackageManager
import android.os.Build.VERSION.SDK_INT
import android.view.View
import androidx.biometric.BiometricManager
import androidx.biometric.BiometricManager.Authenticators.*
import androidx.biometric.BiometricPrompt
import androidx.credentials.*
import androidx.credentials.exceptions.CreateCredentialCancellationException
import androidx.credentials.exceptions.GetCredentialCancellationException
import androidx.fragment.app.FragmentActivity
import androidx.lifecycle.lifecycleScope
import io.github.nativeview.host.WireCodec.ModStatus
import kotlinx.coroutines.*
import org.json.JSONObject
import kotlin.coroutines.resume
import kotlin.coroutines.resumeWithException
import androidx.credentials.exceptions.*
import androidx.credentials.exceptions.publickeycredential.*
import androidx.credentials.exceptions.domerrors.*

private class AuthFailure(val status: ModStatus) : Exception()

/** Optional loginField receives conditional passkey suggestions on Android 15 and later. */
class AndroidBiometricsHost(
    private val activity: FragmentActivity,
    private val loginField: View? = null,
) : BiometricsProvider {
    private val credentials by lazy { CredentialManager.create(activity) }
    private var active: Pair<Long, Job>? = null
    private val conditional get() = SDK_INT >= 35 && loginField != null

    override fun probe(surfaceToken: Long, requestId: Long, authenticator: Authenticator, onDone: (Int, Availability?) -> Unit) {
        val pm = activity.packageManager
        val available = when (authenticator) {
            Authenticator.DeviceCredential -> if (activity.getSystemService(KeyguardManager::class.java)?.isDeviceSecure == true)
                Availability.Available else Availability.NotEnrolled
            Authenticator.Passkey -> if (SDK_INT >= 28) Availability.UnknownEnrollment else Availability.Unavailable
            Authenticator.TouchId, Authenticator.FaceId -> Availability.Unavailable
            else -> {
                val feature = when (authenticator) {
                    Authenticator.Face -> PackageManager.FEATURE_FACE
                    Authenticator.Iris -> PackageManager.FEATURE_IRIS
                    else -> PackageManager.FEATURE_FINGERPRINT
                }
                if (!pm.hasSystemFeature(feature)) Availability.Unavailable
                else when (BiometricManager.from(activity).canAuthenticate(BIOMETRIC_STRONG)) {
                    BiometricManager.BIOMETRIC_ERROR_NONE_ENROLLED -> Availability.NotEnrolled
                    BiometricManager.BIOMETRIC_ERROR_SECURITY_UPDATE_REQUIRED -> Availability.Restricted
                    BiometricManager.BIOMETRIC_SUCCESS -> Availability.UnknownEnrollment
                    else -> Availability.Unavailable
                }
            }
        }
        onDone(ModStatus.OK.code, available)
    }

    override fun isConditionalMediationAvailable(surfaceToken: Long, requestId: Long, onDone: (Int, Boolean?) -> Unit) {
        onDone(ModStatus.OK.code, conditional)
    }

    private fun mapError(error: DomError) = when (error) {
        is NotAllowedError -> ModStatus.CANCELLED
        is InvalidStateError -> ModStatus.INVALID_ARG
        else -> ModStatus.IO_ERROR
    }

    private fun <T> begin(id: Long, done: (Int, T?) -> Unit, run: suspend () -> T) {
        activity.runOnUiThread {
            if (active != null || activity.isDestroyed) {
                done(ModStatus.INVALID_ARG.code, null)
                return@runOnUiThread
            }
            val job = activity.lifecycleScope.launch(start = CoroutineStart.LAZY) {
                var value: T? = null
                val status = try {
                    value = run()
                    ensureActive()
                    ModStatus.OK
                } catch (_: CancellationException) { ModStatus.CANCELLED }
                catch (_: CreateCredentialCancellationException) { ModStatus.CANCELLED }
                catch (_: GetCredentialCancellationException) { ModStatus.CANCELLED }
                catch (e: AuthFailure) { e.status }
                catch (_: NoCredentialException) { ModStatus.NOT_FOUND }
                catch (_: GetCredentialUnsupportedException) { ModStatus.UNSUPPORTED }
                catch (_: CreateCredentialUnsupportedException) { ModStatus.UNSUPPORTED }
                catch (e: CreatePublicKeyCredentialDomException) { mapError(e.domError) }
                catch (e: GetPublicKeyCredentialDomException) { mapError(e.domError) }
                catch (_: UnsupportedOperationException) { ModStatus.UNSUPPORTED }
                catch (_: IllegalArgumentException) { ModStatus.INVALID_ARG }
                catch (_: org.json.JSONException) { ModStatus.INVALID_ARG }
                catch (_: Exception) { ModStatus.IO_ERROR }
                if (active?.second === coroutineContext.job) {
                    active = null
                    done(status.code, if (status == ModStatus.OK) value else null)
                }
            }
            active = id to job
            if (!job.start()) {
                active = null
                done(ModStatus.CANCELLED.code, null)
            }
        }
    }

    override fun authenticate(surfaceToken: Long, requestId: Long, reason: String, allowDeviceCredential: Boolean,
        onDone: (Int, Boolean?) -> Unit) = begin(requestId, onDone) {
        require(reason.isNotBlank())
        if (allowDeviceCredential && SDK_INT < 30) throw UnsupportedOperationException()
        val builder = BiometricPrompt.PromptInfo.Builder().setTitle(reason)
        if (allowDeviceCredential) builder.setAllowedAuthenticators(BIOMETRIC_STRONG or DEVICE_CREDENTIAL)
        else builder.setAllowedAuthenticators(BIOMETRIC_STRONG).setNegativeButtonText(activity.getString(android.R.string.cancel))
        suspendCancellableCoroutine { continuation ->
            val prompt = BiometricPrompt(activity, object : BiometricPrompt.AuthenticationCallback() {
                override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) {
                    if (continuation.isActive) continuation.resume(true)
                }
                override fun onAuthenticationError(errorCode: Int, errString: CharSequence) {
                    if (!continuation.isActive) return
                    when (errorCode) {
                        BiometricPrompt.ERROR_NEGATIVE_BUTTON, BiometricPrompt.ERROR_USER_CANCELED,
                        BiometricPrompt.ERROR_CANCELED -> continuation.cancel()
                        BiometricPrompt.ERROR_LOCKOUT, BiometricPrompt.ERROR_LOCKOUT_PERMANENT ->
                            continuation.resumeWithException(AuthFailure(ModStatus.PERMISSION_DENIED))
                        BiometricPrompt.ERROR_NO_BIOMETRICS, BiometricPrompt.ERROR_NO_DEVICE_CREDENTIAL ->
                            continuation.resumeWithException(AuthFailure(ModStatus.NOT_FOUND))
                        BiometricPrompt.ERROR_HW_NOT_PRESENT, BiometricPrompt.ERROR_HW_UNAVAILABLE ->
                            continuation.resumeWithException(AuthFailure(ModStatus.UNSUPPORTED))
                        else -> continuation.resume(false)
                    }
                }
            })
            continuation.invokeOnCancellation { activity.runOnUiThread { prompt.cancelAuthentication() } }
            prompt.authenticate(builder.build())
        }
    }

    private fun JSONObject.bindRp(key: String, rp: String) {
        require(rp.length in 1..253 && rp.split('.').all {
            it.matches(Regex("[a-zA-Z0-9](?:[a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?"))
        } && (!has(key) || getString(key) == rp))
        put(key, rp)
    }

    override fun createPasskey(surfaceToken: Long, requestId: Long, options: PasskeyRegistration,
        onDone: (Int, String?) -> Unit) = begin(requestId, onDone) {
        val json = JSONObject(options.optionsJson)
        json.getJSONObject("rp").bindRp("id", options.rpId)
        val selection = json.optJSONObject("authenticatorSelection") ?: JSONObject()
        selection.put("residentKey", options.residentKey.name.lowercase())
        selection.put("requireResidentKey", options.residentKey == Verification.Required)
        selection.put("userVerification", options.userVerification.name.lowercase())
        json.put("authenticatorSelection", selection)
        val result = credentials.createCredential(activity, CreatePublicKeyCredentialRequest(json.toString()))
        (result as CreatePublicKeyCredentialResponse).registrationResponseJson
    }

    override fun authenticatePasskey(surfaceToken: Long, requestId: Long, options: PasskeyAssertion,
        onDone: (Int, String?) -> Unit) = begin(requestId, onDone) {
        val json = JSONObject(options.optionsJson)
        json.bindRp("rpId", options.rpId)
        json.put("userVerification", options.userVerification.name.lowercase())
        val request = GetCredentialRequest(listOf(GetPublicKeyCredentialOption(json.toString())))
        val response = if (options.conditional) {
            if (!conditional) throw UnsupportedOperationException()
            val field = requireNotNull(loginField)
            try {
                suspendCancellableCoroutine<GetCredentialResponse> { continuation ->
                    field.pendingGetCredentialRequest = PendingGetCredentialRequest(request) {
                        if (continuation.isActive) continuation.resume(it)
                    }
                }
            } finally {
                field.pendingGetCredentialRequest = null
            }
        } else credentials.getCredential(activity, request)
        (response.credential as PublicKeyCredential).authenticationResponseJson
    }

    override fun abort(surfaceToken: Long) {
        activity.runOnUiThread { active?.second?.cancel() }
    }

    override fun cancel(surfaceToken: Long, requestId: Long) {
        activity.runOnUiThread {
            val current = active
            if (current != null && current.first == requestId) {
                active = null
                current.second.cancel()
            }
        }
    }
}
