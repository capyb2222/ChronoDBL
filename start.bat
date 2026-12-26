@echo off
title ChronoDBL
cd /d "%~dp0"
where cargo >nul 2>nul
if errorlevel 1 (
    echo Rust is missing. Install it from https://rustup.rs and open this file again.
    pause
    exit /b 1
)
echo Starting, the first time takes a minute...
cargo run --quiet --release
if errorlevel 1 pause
