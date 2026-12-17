# Docker as a place for PHP (ADR 0010, ticket #302)

Measures how long `php` takes to start in a container whose folder is bind-mounted from the host.
Needs Docker; the image is `php:8.3-cli-alpine`. PowerShell:

```powershell
$d = 'C:\Users\Public\phpr-docker-spike'; New-Item -ItemType Directory -Force $d | Out-Null
'<?php echo PHP_VERSION, " ", __FILE__, "\n";' | Set-Content "$d\t.php"
# One container per command
1..3 | % { (Measure-Command { docker run --rm -v "${d}:/app" -w /app php:8.3-cli-alpine php t.php }).TotalSeconds }
# A running container
docker run -d --name phpr-spike -v "${d}:/app" -w /app php:8.3-cli-alpine sleep 600
1..3 | % { (Measure-Command { docker exec -w /app phpr-spike php t.php }).TotalSeconds }
docker rm -f phpr-spike
```

Result of 2026-12-17 (Docker Desktop 29.10.1, Windows 11): `run` 2.13 s, 4.97 s, 0.74 s; `exec`
0.19 s, 0.16 s, 0.16 s. `__FILE__` is the container path (`/app/t.php`).
