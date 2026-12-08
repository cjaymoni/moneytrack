# Google sign-in and Picker settings

The shared ledger signs in with Google and opens Google's Picker. The settings both apps need
for that live in one file at the root of the repository, `.env`. Git ignores it, so a value
can change without a commit. `.env.example` lists the keys.

```
cp .env.example .env    # then fill it in
```

| Key | What it is | Where it comes from |
|---|---|---|
| `GOOGLE_PROJECT_ID` | The Cloud project's id, for finding it in the console | Project dashboard |
| `GOOGLE_PROJECT_NUMBER` | The project's number, which the Picker takes as its app id; the prefix on every client id | Project dashboard |
| `GOOGLE_ANDROID_CLIENT_ID` | The Android OAuth client | Google Auth Platform → Clients |
| `GOOGLE_IOS_CLIENT_ID` | The iOS OAuth client | Google Auth Platform → Clients |
| `GOOGLE_IOS_URL_SCHEME` | The iOS client id reversed (`com.googleusercontent.apps.<number>-<id>`), which Google returns the sign-in through | Shown beside the iOS client |
| `GOOGLE_PICKER_API_KEY` | The key the Picker opens with, restricted to the Picker API | APIs & Services → Credentials |

Keep the file to plain `KEY=value` lines, with no comments and no quotes: Xcode reads it
directly as build settings (`ios/Config/Google.xcconfig`). Android reads it in
`android/app/build.gradle.kts` into `BuildConfig`. On iOS it reaches `Info.plist` through
`ios/Config/Info.plist`.

None of these is secret. Google ties the Android client to the package `gh.moneytrack.app` and
its signing key's SHA-1, the iOS client to the bundle id `gh.moneytrack.app`, and the Picker key
to the project. Android and iOS clients have no client secret, and none goes in this file.

A build without `.env`, or with a value missing, still builds. The app then says sharing is not
set up (`GoogleSettings` returns nothing on both).

## When something changes

- **A new signing key.** For a release build or Play App Signing, add another Android client
  in the console for that key's SHA-1. The client id in `.env` stays the debug one, because
  Android matches the client by package and key, not by the id.
- **After editing `.env`.** Rebuild. Gradle notices the change itself. Xcode may need a clean
  build (Product → Clean Build Folder) to pick it up.
