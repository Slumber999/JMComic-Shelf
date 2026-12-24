# Publish an existing local x64 release. Run pnpm release:win to build first.
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$source = (Resolve-Path "$root/src-tauri/target/release/jmcomic-shelf.exe").Path
$directory = (Resolve-Path "$root/../jm-history-version").Path
$version = (Get-Content "$root/src-tauri/tauri.conf.json" -Raw | ConvertFrom-Json).version
$target = Join-Path $directory "jmcomic-shelf-v$version-win64.exe"

# Read LABEL_SECURITY_INFORMATION directly, independent of the Windows language.
if (-not ('ShelfFileLabel' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;

public static class ShelfFileLabel {
    [DllImport("advapi32.dll", CharSet = CharSet.Unicode)]
    static extern uint GetNamedSecurityInfo(string name, int type, uint info,
        IntPtr owner, IntPtr group, IntPtr dacl, IntPtr sacl, out IntPtr descriptor);
    [DllImport("kernel32.dll")]
    static extern IntPtr LocalFree(IntPtr ptr);

    public static string Read(string path) {
        IntPtr sd;
        var nil = IntPtr.Zero;
        uint error = GetNamedSecurityInfo(path, 1, 0x10, nil, nil, nil, nil, out sd);
        if (error != 0) throw new Win32Exception((int)error);
        try {
            // Mandatory label ACEs are not ordinary access rules.
            return ToSddl(sd);
        } finally { LocalFree(sd); }
    }
    [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool ConvertSecurityDescriptorToStringSecurityDescriptor(
        IntPtr sd, uint revision, uint info, out IntPtr text, IntPtr length);
    static string ToSddl(IntPtr sd) {
        IntPtr text;
        if (!ConvertSecurityDescriptorToStringSecurityDescriptor(sd, 1, 0x10, out text, IntPtr.Zero))
            throw new Win32Exception(Marshal.GetLastWin32Error());
        try { return Marshal.PtrToStringUni(text); }
        finally { LocalFree(text); }
    }
}
'@
}

function Assert-MediumIntegrity([string]$Path) {
    $label = [ShelfFileLabel]::Read($Path)
    # Unlabelled NTFS files have effective medium integrity.
    if ($label -and $label -notmatch '^S:(?:P|AI|AR)*\(ML;[^;]*;[^;]*;;;(ME|S-1-16-8192)\)$') {
        throw "Unexpected integrity label on $Path ($label). Publication stopped."
    }
}

if ((Get-Item $source).VersionInfo.FileVersion -ne $version) { throw 'Version mismatch' }
if (Get-Process jmcomic* -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $target }) {
    throw "Close $target before publishing."
}
Assert-MediumIntegrity $source
Assert-MediumIntegrity $directory
$hash = (Get-FileHash $source).Hash
function Assert-Artifact([string]$Path) {
    Assert-MediumIntegrity $Path
    if ((Get-FileHash $Path).Hash -ne $hash) { throw "SHA256 mismatch on $Path" }
}

# Stage inside the destination. Moving from .tmp-build can carry a Low label.
$stage = Join-Path $directory ('.publish-' + [guid]::NewGuid() + '.exe')
try {
    [IO.File]::Copy($source, $stage, $false)
    Assert-Artifact $stage
    [IO.File]::Move($stage, $target, $true)
    Assert-Artifact $target
    Write-Output "Verified $target (Medium, SHA256 $hash)"
} finally {
    if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage }
}
