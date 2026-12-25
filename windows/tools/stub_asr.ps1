# Minimal stand-in for an OpenAI-compatible /v1/audio/transcriptions server.
# Used by e2e.ps1 so the smoke test needs no ASR credentials and no network.
param(
    [int]$Port = 8123,
    [string]$Text = "这是一段测试文字"
)

$listener = New-Object System.Net.HttpListener
$listener.Prefixes.Add("http://localhost:$Port/")
$listener.Start()

while ($true) {
    $ctx = $listener.GetContext()
    $len = [int]$ctx.Request.ContentLength
    if ($len -gt 0) {
        $buf = New-Object byte[] $len
        $null = $ctx.Request.InputStream.Read($buf, 0, $len)
    }
    $body = [System.Text.Encoding]::UTF8.GetBytes((@{ text = $Text } | ConvertTo-Json -Compress))
    $ctx.Response.ContentType = "application/json; charset=utf-8"
    $ctx.Response.OutputStream.Write($body, 0, $body.Length)
    $ctx.Response.Close()
}
