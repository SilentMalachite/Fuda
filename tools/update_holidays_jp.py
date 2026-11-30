#!/usr/bin/env python3
"""内閣府「国民の祝日」CSV（Shift_JIS/CP932）を fuda 用の UTF-8 CSV へ変換するスクリプト。

仕様（docs/SPEC.md §8.9 / §11.2）:
- 入力: 内閣府 syukujitsu.csv（https://www8.cao.go.jp/chosei/shukujitsu/syukujitsu.csv）
        例: 国民の祝日・休日月日,国民の祝日・休日名称 / 2026/11/23,勤労感謝の日
- 出力: data/holidays_jp.csv（UTF-8 / BOMなし / LF改行 / ヘッダなし / 日付昇順）
        形式: YYYY-MM-DD,名前
- アプリ本体は一切ネットワーク接続せず、生成した data/holidays_jp.csv を include_str! で埋め込む。
"""

from __future__ import annotations

import argparse
import csv
import datetime
import http.client
import io
import os
import shutil
import ssl
import subprocess
import sys
import tempfile
import urllib.error
import urllib.request
from pathlib import Path

CABINET_OFFICE_CSV_URL = "https://www8.cao.go.jp/chosei/shukujitsu/syukujitsu.csv"
CABINET_OFFICE_GUIDE_URL = "https://www8.cao.go.jp/chosei/shukujitsu/gaiyou.html"

EXPECTED_HEADER_DATE = "国民の祝日・休日月日"
EXPECTED_HEADER_NAME = "国民の祝日・休日名称"

# 国民の祝日に関する法律の施行年（1948年）より前は不正値として弾く
MIN_HOLIDAY_YEAR = 1948
# 誤った URL 指定による過大メモリ消費を防ぐ上限（実ファイルは約 25 KB）
MAX_CSV_BYTES = 5 * 1024 * 1024

REPO_ROOT = Path(__file__).resolve().parent.parent
DEFAULT_OUTPUT_PATH = REPO_ROOT / "data" / "holidays_jp.csv"


class HolidayCsvError(ValueError):
    """入力 CSV の形式・文字コード・整合性に問題があるときの例外。"""


def decode_cabinet_csv(raw_bytes: bytes, encoding: str = "auto") -> str:
    """内閣府 CSV バイト列をデコードしてテキストにする。

    `encoding="auto"` の場合は CP932（Shift_JIS 系）を優先し、最初の非空行に見出しがあるか確認する。
    """
    if not raw_bytes:
        raise HolidayCsvError("入力 CSV が空です。")

    candidates = ["cp932", "utf-8-sig"] if encoding == "auto" else [encoding]
    last_err: UnicodeDecodeError | None = None
    decoded_any = False
    for enc in candidates:
        try:
            text = raw_bytes.decode(enc)
        except LookupError as err:
            raise HolidayCsvError(f"未知の文字コード名です: {enc!r}") from err
        except UnicodeDecodeError as err:
            last_err = err
            continue

        decoded_any = True
        if encoding != "auto":
            return text

        non_empty_lines = [line for line in text.splitlines() if line.strip()]
        if non_empty_lines and EXPECTED_HEADER_DATE in non_empty_lines[0]:
            return text

    if not decoded_any and last_err is not None:
        raise HolidayCsvError(f"文字コードの変換に失敗しました: {last_err}") from last_err
    raise HolidayCsvError(
        f"1行目の見出しに「{EXPECTED_HEADER_DATE}」が見つかりません。"
        "内閣府の syukujitsu.csv であるか確認してください。"
    )


def parse_cabinet_date(raw_date: str) -> datetime.date:
    """`YYYY/M/D` または `YYYY-MM-DD` 形式（4桁年・1948年以降）の日付文字列を厳密に解析する。"""
    text = raw_date.strip()
    sep = "/" if "/" in text else "-"
    parts = text.split(sep)
    if (
        len(parts) != 3
        or not all(p.isascii() and p.isdigit() for p in parts)
        or len(parts[0]) != 4
        or len(parts[1]) not in (1, 2)
        or len(parts[2]) not in (1, 2)
    ):
        raise HolidayCsvError(f"日付の形式が不正です: {raw_date!r}")
    year, month, day = (int(p) for p in parts)
    if year < MIN_HOLIDAY_YEAR:
        raise HolidayCsvError(
            f"年が想定範囲（{MIN_HOLIDAY_YEAR}年以降）を下回っています: {raw_date!r}"
        )
    try:
        return datetime.date(year, month, day)
    except ValueError as err:
        raise HolidayCsvError(f"実在しない日付です: {raw_date!r}") from err


def convert_cabinet_csv_text(csv_text: str) -> list[tuple[datetime.date, str]]:
    """デコード済みの内閣府 CSV テキストを `(日付, 祝日名)` の昇順リストへ変換・検証する。"""
    reader = csv.reader(io.StringIO(csv_text))
    rows = [row for row in reader if any(cell.strip() for cell in row)]
    if not rows:
        raise HolidayCsvError("CSV にデータ行がありません。")

    header = [col.strip().lstrip("\ufeff") for col in rows[0]]
    if len(header) != 2 or header[0] != EXPECTED_HEADER_DATE or header[1] != EXPECTED_HEADER_NAME:
        raise HolidayCsvError(
            f"想定外のヘッダ行です: {header!r} "
            f"(期待: [{EXPECTED_HEADER_DATE!r}, {EXPECTED_HEADER_NAME!r}])"
        )

    seen_dates: set[datetime.date] = set()
    holidays: list[tuple[datetime.date, str]] = []
    for line_no, row in enumerate(rows[1:], start=2):
        if len(row) != 2:
            raise HolidayCsvError(f"{line_no}行目の列数が 2 ではありません: {row!r}")
        date_val = parse_cabinet_date(row[0])
        name = row[1].strip()
        if not name:
            raise HolidayCsvError(f"{line_no}行目の祝日名が空です: {row!r}")
        if "," in name or "\n" in name or "\r" in name:
            raise HolidayCsvError(
                f"{line_no}行目の祝日名に使用できない文字（カンマ・改行）が含まれています: {name!r}"
            )
        if date_val in seen_dates:
            raise HolidayCsvError(f"{line_no}行目で日付が重複しています: {date_val.isoformat()}")
        seen_dates.add(date_val)
        holidays.append((date_val, name))

    if not holidays:
        raise HolidayCsvError("祝日データが 0 件です。")

    holidays.sort(key=lambda item: item[0])

    # SPEC §8.9 の「min_year〜max_year 収録」表示と矛盾しないよう、途中の年の欠損を検知する
    min_year = holidays[0][0].year
    max_year = holidays[-1][0].year
    years_present = {day.year for day, _ in holidays}
    missing_years = sorted(set(range(min_year, max_year + 1)) - years_present)
    if missing_years:
        preview = ", ".join(str(y) for y in missing_years[:5])
        raise HolidayCsvError(
            f"収録年（{min_year}〜{max_year}）に祝日データが 1 件もない年があります: {preview}"
        )

    return holidays


def format_fuda_holidays_csv(holidays: list[tuple[datetime.date, str]]) -> str:
    """`(日付, 祝日名)` のリストを fuda 同梱用 CSV（UTF-8・LF・ヘッダなし）へ整形する。"""
    return "".join(f"{day.isoformat()},{name}\n" for day, name in holidays)


def write_utf8_atomic(output_path: Path, content: str) -> None:
    """一時ファイル経由で UTF-8（LF・BOMなし）を安全に書き込む。"""
    output_path.parent.mkdir(parents=True, exist_ok=True)
    fd, tmp_name = tempfile.mkstemp(
        prefix=f".{output_path.name}.",
        suffix=".tmp",
        dir=str(output_path.parent),
    )
    tmp_path = Path(tmp_name)
    try:
        with os.fdopen(fd, "w", encoding="utf-8", newline="\n") as fh:
            fh.write(content)
            fh.flush()
            os.fsync(fh.fileno())
        os.chmod(tmp_path, 0o644)
        os.replace(tmp_path, output_path)
    except Exception:
        if tmp_path.exists():
            tmp_path.unlink()
        raise


def build_ssl_context() -> ssl.SSLContext:
    """TLS 証明書検証を有効にした SSLContext を返す。

    macOS の Python.org 版などで既定の CA バンドルが未設定（cafile=None）の場合のみ、
    OS 標準の CA 証明書バンドル（/etc/ssl/cert.pem 等）をフォールバック参照する。
    """
    verify_paths = ssl.get_default_verify_paths()
    if verify_paths.cafile or verify_paths.capath:
        return ssl.create_default_context()
    for candidate in (
        Path("/etc/ssl/cert.pem"),
        Path("/etc/ssl/certs/ca-certificates.crt"),
        Path("/etc/pki/tls/certs/ca-bundle.crt"),
    ):
        if candidate.is_file():
            return ssl.create_default_context(cafile=str(candidate))
    return ssl.create_default_context()


class _HttpsOnlyRedirectHandler(urllib.request.HTTPRedirectHandler):
    """リダイレクト先も https:// に限定するハンドラ。"""

    def redirect_request(self, req, fp, code, msg, headers, newurl):
        if not newurl.startswith("https://"):
            if fp is not None:
                fp.close()
            raise HolidayCsvError(
                f"安全のため https:// 以外へのリダイレクトは拒否しました: {newurl!r}"
            )
        return super().redirect_request(req, fp, code, msg, headers, newurl)


def _check_payload_size(data: bytes) -> bytes:
    if len(data) > MAX_CSV_BYTES:
        raise HolidayCsvError(
            f"取得サイズが上限（{MAX_CSV_BYTES} バイト）を超えました。"
            "取得先 URL が正しいか確認してください。"
        )
    return data


def fetch_with_curl(url: str, timeout_secs: float = 30.0) -> bytes:
    """OS 標準の curl（OS 証明書ストアで TLS 検証・HTTPS 固定）を使って CSV を取得する。"""
    if not url.startswith("https://"):
        raise HolidayCsvError(f"安全のため https:// 以外の URL は取得できません: {url!r}")
    curl_bin = shutil.which("curl")
    if curl_bin is None:
        raise HolidayCsvError("curl が見つからないためフォールバック取得できませんでした。")
    max_time = str(max(1, int(timeout_secs)))
    try:
        completed = subprocess.run(
            [
                curl_bin,
                "--fail",
                "--silent",
                "--show-error",
                "--location",
                "--proto",
                "=https",
                "--proto-redir",
                "=https",
                "--max-filesize",
                str(MAX_CSV_BYTES),
                "--max-time",
                max_time,
                "--",
                url,
            ],
            capture_output=True,
            check=True,
        )
    except subprocess.CalledProcessError as err:
        stderr = err.stderr.decode("utf-8", errors="replace").strip()
        raise HolidayCsvError(f"curl による取得に失敗しました: {stderr or err}") from err
    return _check_payload_size(completed.stdout)


def fetch_cabinet_csv(url: str = CABINET_OFFICE_CSV_URL, timeout_secs: float = 30.0) -> bytes:
    """内閣府公式サイトから祝日 CSV をダウンロードする。

    Python OpenSSL の CA 証明書チェーン不足で検証失敗した場合のみ、
    OS 証明書ストアで厳格な TLS 検証を行うシステム標準 curl へフォールバックする。
    """
    if not url.startswith("https://"):
        raise HolidayCsvError(f"安全のため https:// 以外の URL は取得できません: {url!r}")
    req = urllib.request.Request(
        url,
        headers={"User-Agent": "fuda-holiday-updater/1.0"},
    )
    context = build_ssl_context()
    opener = urllib.request.build_opener(
        urllib.request.HTTPSHandler(context=context),
        _HttpsOnlyRedirectHandler(),
    )
    try:
        with opener.open(req, timeout=timeout_secs) as resp:
            return _check_payload_size(resp.read(MAX_CSV_BYTES + 1))
    except urllib.error.URLError as err:
        if isinstance(err.reason, ssl.SSLCertVerificationError) and shutil.which("curl"):
            return fetch_with_curl(url=url, timeout_secs=timeout_secs)
        raise


def convert_bytes(
    raw_bytes: bytes, encoding: str = "auto"
) -> tuple[str, list[tuple[datetime.date, str]]]:
    """入力バイト列を変換し、出力テキストと解析済み一覧を返す。"""
    text = decode_cabinet_csv(raw_bytes, encoding=encoding)
    holidays = convert_cabinet_csv_text(text)
    return format_fuda_holidays_csv(holidays), holidays


def build_arg_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        description=(
            "内閣府「国民の祝日」CSV（Shift_JIS/CP932）を "
            "fuda 用の UTF-8 CSV（data/holidays_jp.csv）に変換します。"
        )
    )
    source = parser.add_mutually_exclusive_group(required=True)
    source.add_argument(
        "--input",
        type=Path,
        help="事前にダウンロードした内閣府 syukujitsu.csv のパス",
    )
    source.add_argument(
        "--fetch",
        action="store_true",
        help=f"内閣府公式サイト（{CABINET_OFFICE_CSV_URL}）から取得して変換する",
    )
    parser.add_argument(
        "--url",
        default=CABINET_OFFICE_CSV_URL,
        help="--fetch 時の取得先 URL（既定: 内閣府公式 CSV）",
    )
    parser.add_argument(
        "--encoding",
        default="auto",
        help="入力 CSV の文字コード（既定: auto［cp932 → utf-8-sig］）",
    )
    parser.add_argument(
        "--output",
        type=Path,
        default=DEFAULT_OUTPUT_PATH,
        help=f"出力先ファイルパス（既定: {DEFAULT_OUTPUT_PATH}）",
    )
    parser.add_argument(
        "--dry-run",
        action="store_true",
        help="ファイルを書き込まず、件数と収録年範囲の検証のみ行う",
    )
    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_arg_parser()
    args = parser.parse_args(argv)

    try:
        if args.fetch:
            raw_bytes = fetch_cabinet_csv(url=args.url)
            source_desc = args.url
        else:
            raw_bytes = args.input.read_bytes()
            source_desc = str(args.input)

        output_text, holidays = convert_bytes(raw_bytes, encoding=args.encoding)
        min_year = holidays[0][0].year
        max_year = holidays[-1][0].year

        if args.dry_run:
            print(
                f"[dry-run] 検証成功: {len(holidays)} 件 "
                f"（{min_year}年〜{max_year}年、入力: {source_desc}）"
            )
        else:
            write_utf8_atomic(args.output, output_text)
            print(
                f"変換完了: {args.output} "
                f"（{len(holidays)} 件、{min_year}年〜{max_year}年、入力: {source_desc}）"
            )
            print(f"出典・利用規約の確認先: {CABINET_OFFICE_GUIDE_URL}")
        return 0
    except (HolidayCsvError, OSError, urllib.error.URLError, http.client.HTTPException) as err:
        print(f"エラー: {err}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
