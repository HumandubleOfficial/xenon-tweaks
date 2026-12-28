**Windows Defender flags this version as malware.** It may block or delete the download.

- On the developer's PC it reported `Trojan:Win32/Bearfoos.B!ml`. Microsoft's online scanner reports `Trojan:Script/Wacatac.C!ml`. Names that end in `!ml` are guesses by machine learning, not matches with known malware.
- The developer believes this is a false alarm. The app changes registry settings and services, asks for admin rights and can update itself, which malware does too.
- That is not confirmed. The file was sent to Microsoft on 28 December 2026, and their final answer is still pending.
- Do not turn Defender off or add an exception to run this. If you are not sure, wait for Microsoft's answer.
- The app is not code signed. GitHub built it from the public source code, so you can read the code or build it yourself.
