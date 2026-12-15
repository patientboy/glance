# Signing the Windows installer

Glance's Windows installer is built unsigned. That works, but Windows SmartScreen warns on
first run ("Windows protected your PC" → **More info → Run anyway**). Microsoft Defender may
also look harder at an unsigned app that can share the screen and control the mouse and
keyboard, which **Share this computer** does.

The build can sign everything it produces (`glance.exe` and the installer) once you have a
code-signing certificate. Signing is off until you add one secret.

## How it works

The Windows job in `.github/workflows/build.yml` reads the repository secret
**`WINDOWS_SIGN_COMMAND`**. If it's set, the job passes it to Tauri as
[`bundle.windows.signCommand`](https://v2.tauri.app/distribute/sign/windows/), which runs it
once for every file to sign, with `%1` replaced by the file's path. If it isn't set, nothing
changes: the build stays unsigned.

Add the secret under **Settings → Secrets and variables → Actions → New repository secret**.

## Examples

**Azure Trusted Signing** (Microsoft's signing service, the simplest option today). Create a
Trusted Signing account and certificate profile, then use
[`trusted-signing-cli`](https://github.com/Levminer/trusted-signing-cli). Install it in the
workflow before the build (`cargo install trusted-signing-cli`), and set the `AZURE_CLIENT_ID`,
`AZURE_CLIENT_SECRET` and `AZURE_TENANT_ID` secrets as environment variables of the build
step. Then set `WINDOWS_SIGN_COMMAND` to:

```
trusted-signing-cli -e https://<region>.codesigning.azure.net -a <account> -c <certificate-profile> -d Glance %1
```

**A certificate in a cloud HSM or on the runner** (e.g. via your CA's signing tool): any
command that signs the file given as `%1` works, for example:

```
signtool sign /fd SHA256 /tr http://timestamp.digicert.com /td SHA256 /sha1 <thumbprint> %1
```

(`signtool` isn't on the runner's PATH; use its full path under
`C:\Program Files (x86)\Windows Kits\10\bin\<version>\x64\`.)

Since 2023, new code-signing certificates have to live in hardware or a cloud HSM, so a
plain `.pfx` file in a secret usually isn't an option any more.

## After signing

- SmartScreen still builds reputation per certificate, so warnings can continue for a while
  with a new certificate. EV certificates and Trusted Signing get reputation faster.
- If Defender flags Glance anyway, submit the signed installer to Microsoft as a false
  positive at <https://www.microsoft.com/wdsi/filesubmission>.
