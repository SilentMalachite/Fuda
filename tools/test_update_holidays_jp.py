#!/usr/bin/env python3
"""tools/update_holidays_jp.py のユニットテスト（標準ライブラリ unittest のみ）。"""

from __future__ import annotations

import datetime
import io
import os
import ssl
import stat
import sys
import tempfile
import unittest
import urllib.error
import urllib.request
from pathlib import Path
from unittest import mock

# `python3 -m unittest tools/test_update_holidays_jp.py` でも直接インポートできるようにする
TOOLS_DIR = str(Path(__file__).resolve().parent)
if TOOLS_DIR not in sys.path:
    sys.path.insert(0, TOOLS_DIR)

from update_holidays_jp import (  # noqa: E402
    DEFAULT_OUTPUT_PATH,
    MAX_CSV_BYTES,
    HolidayCsvError,
    _HttpsOnlyRedirectHandler,
    convert_bytes,
    fetch_cabinet_csv,
    main,
    parse_cabinet_date,
)


class UpdateHolidaysJpTest(unittest.TestCase):
    def test_cp932_crlf_csv_is_converted_to_sorted_utf8_lf(self) -> None:
        raw_text = (
            "国民の祝日・休日月日,国民の祝日・休日名称\r\n"
            "2026/11/23,勤労感謝の日\r\n"
            "2025/1/1,元日\r\n"
            "2026/5/4,みどりの日\r\n"
            "2026/5/6,休日\r\n"
            "\r\n"
        )
        raw_bytes = raw_text.encode("cp932")

        output, holidays = convert_bytes(raw_bytes)
        self.assertEqual(
            holidays,
            [
                (datetime.date(2025, 1, 1), "元日"),
                (datetime.date(2026, 5, 4), "みどりの日"),
                (datetime.date(2026, 5, 6), "休日"),
                (datetime.date(2026, 11, 23), "勤労感謝の日"),
            ],
        )
        self.assertEqual(
            output,
            "2025-01-01,元日\n2026-05-04,みどりの日\n2026-05-06,休日\n2026-11-23,勤労感謝の日\n",
        )
        self.assertNotIn("\r", output)
        self.assertFalse(output.startswith("\ufeff"))

    def test_utf8_bom_and_leading_blank_line_inputs_are_handled(self) -> None:
        utf8_bom = (
            "国民の祝日・休日月日,国民の祝日・休日名称\n"
            "2024/2/23,天皇誕生日\n"
        ).encode("utf-8-sig")
        output, holidays = convert_bytes(utf8_bom)
        self.assertEqual(len(holidays), 1)
        self.assertEqual(output, "2024-02-23,天皇誕生日\n")

        # 先頭空行つきの CP932 も正しくデコードできること
        leading_blank_cp932 = (
            "\r\n"
            "国民の祝日・休日月日,国民の祝日・休日名称\r\n"
            "2026/1/1,元日\r\n"
        ).encode("cp932")
        output2, holidays2 = convert_bytes(leading_blank_cp932)
        self.assertEqual(len(holidays2), 1)
        self.assertEqual(output2, "2026-01-01,元日\n")

    def test_rejects_bom_only_invalid_header_years_gaps_duplicates_and_commas(self) -> None:
        # 空入力・BOM のみ・改行のみでも IndexError を出さず HolidayCsvError にする
        for empty_like in (b"", b"\xef\xbb\xbf", b"\r\n"):
            with self.assertRaises(HolidayCsvError):
                convert_bytes(empty_like)

        # 想定外ヘッダ・3列ヘッダ
        with self.assertRaises(HolidayCsvError):
            convert_bytes("date,name\n2026/1/1,元日\n".encode("cp932"))
        with self.assertRaises(HolidayCsvError):
            convert_bytes(
                "国民の祝日・休日月日,国民の祝日・休日名称,余分な列\n2026/1/1,元日\n".encode(
                    "cp932"
                )
            )

        # 2桁年・1948年未満・実在しない日付
        for bad_date in ("55/1/1", "1947/1/1", "2026/001/1", "2026/2/29"):
            with self.assertRaises(HolidayCsvError):
                parse_cabinet_date(bad_date)

        # 収録年の歯抜け（2024 と 2026 で 2025 が欠損）
        gap_csv = (
            "国民の祝日・休日月日,国民の祝日・休日名称\n"
            "2024/1/1,元日\n"
            "2026/1/1,元日\n"
        ).encode("cp932")
        with self.assertRaises(HolidayCsvError):
            convert_bytes(gap_csv)

        # 重複日付
        dup_csv = (
            "国民の祝日・休日月日,国民の祝日・休日名称\n"
            "2026/1/1,元日\n"
            "2026/1/1,元日\n"
        ).encode("cp932")
        with self.assertRaises(HolidayCsvError):
            convert_bytes(dup_csv)

        # 未知の文字コード指定は LookupError ではなく HolidayCsvError にする
        with self.assertRaises(HolidayCsvError):
            convert_bytes(
                "国民の祝日・休日月日,国民の祝日・休日名称\n2026/1/1,元日\n".encode("utf-8"),
                encoding="no-such-codec",
            )

        # 名称にカンマを含む
        comma_csv = (
            '国民の祝日・休日月日,国民の祝日・休日名称\n'
            '2026/1/1,"元日,予備"\n'
        ).encode("cp932")
        with self.assertRaises(HolidayCsvError):
            convert_bytes(comma_csv)

    def test_cli_converts_file_and_dry_run_does_not_write(self) -> None:
        sample = (
            "国民の祝日・休日月日,国民の祝日・休日名称\r\n"
            "2025/1/1,元日\r\n"
            "2026/11/23,勤労感謝の日\r\n"
        ).encode("cp932")

        with tempfile.TemporaryDirectory() as tmp:
            tmp_dir = Path(tmp)
            src = tmp_dir / "syukujitsu.csv"
            dst = tmp_dir / "data" / "holidays_jp.csv"
            src.write_bytes(sample)

            # --dry-run では出力ファイルを作らない
            rc_dry = main(["--input", str(src), "--output", str(dst), "--dry-run"])
            self.assertEqual(rc_dry, 0)
            self.assertFalse(dst.exists())

            # 通常変換では UTF-8 LF（POSIX では 0644）ファイルが生成される
            rc = main(["--input", str(src), "--output", str(dst)])
            self.assertEqual(rc, 0)
            self.assertEqual(
                dst.read_bytes(),
                "2025-01-01,元日\n2026-11-23,勤労感謝の日\n".encode("utf-8"),
            )
            if os.name == "posix":
                self.assertEqual(stat.S_IMODE(dst.stat().st_mode), 0o644)

            # 不正な --encoding 指定でもトレースバックを出さず終了コード 1 を返す
            rc_bad_enc = main(["--input", str(src), "--encoding", "no-such-codec", "--dry-run"])
            self.assertEqual(rc_bad_enc, 1)

    def test_fetch_guards_https_redirect_size_limit_and_curl_fallback(self) -> None:
        with self.assertRaises(HolidayCsvError):
            fetch_cabinet_csv("http://example.com/syukujitsu.csv")

        # https -> http リダイレクトを拒否し、応答ストリームを閉じる
        handler = _HttpsOnlyRedirectHandler()
        req = urllib.request.Request("https://www8.cao.go.jp/chosei/shukujitsu/syukujitsu.csv")
        fake_fp = mock.MagicMock()
        with self.assertRaises(HolidayCsvError):
            handler.redirect_request(req, fake_fp, 302, "Found", {}, "http://example.com/x.csv")
        fake_fp.close.assert_called_once()

        # 5 MB 超過レスポンスを拒否する
        oversized = io.BytesIO(b"a" * (MAX_CSV_BYTES + 1))

        class _FakeResp:
            def __enter__(self) -> io.BytesIO:
                return oversized

            def __exit__(self, *args: object) -> None:
                return None

        fake_opener = mock.MagicMock()
        fake_opener.open.return_value = _FakeResp()
        with (
            mock.patch("update_holidays_jp.urllib.request.build_opener", return_value=fake_opener),
            self.assertRaises(HolidayCsvError),
        ):
            fetch_cabinet_csv("https://www8.cao.go.jp/chosei/shukujitsu/syukujitsu.csv")

        # SSL 証明書検証エラー時のみ curl へフォールバックする
        ssl_err = urllib.error.URLError(ssl.SSLCertVerificationError(1, "verify failed"))
        expected = "国民の祝日・休日月日,国民の祝日・休日名称\n2026/1/1,元日\n".encode("cp932")
        fake_err_opener = mock.MagicMock()
        fake_err_opener.open.side_effect = ssl_err
        with (
            mock.patch(
                "update_holidays_jp.urllib.request.build_opener", return_value=fake_err_opener
            ),
            mock.patch("update_holidays_jp.shutil.which", return_value="/usr/bin/curl"),
            mock.patch("update_holidays_jp.fetch_with_curl", return_value=expected) as mock_curl,
        ):
            fetched = fetch_cabinet_csv("https://www8.cao.go.jp/chosei/shukujitsu/syukujitsu.csv")
            self.assertEqual(fetched, expected)
            mock_curl.assert_called_once()

    def test_bundled_data_holidays_jp_csv_is_valid_utf8_and_contains_2026_holiday(self) -> None:
        self.assertTrue(
            DEFAULT_OUTPUT_PATH.is_file(),
            f"{DEFAULT_OUTPUT_PATH} が存在しません",
        )
        raw = DEFAULT_OUTPUT_PATH.read_bytes()
        self.assertFalse(raw.startswith(b"\xef\xbb\xbf"), "UTF-8 BOM が含まれています")
        self.assertNotIn(b"\r", raw, "CRLF 改行が含まれています")

        lines = raw.decode("utf-8").splitlines()
        self.assertGreater(len(lines), 1000)

        prev_date: datetime.date | None = None
        seen_2026_11_23 = False
        for line in lines:
            date_str, sep, name = line.partition(",")
            self.assertEqual(sep, ",")
            self.assertEqual(len(date_str), 10)
            parsed = datetime.date.fromisoformat(date_str)
            if prev_date is not None:
                self.assertLess(prev_date, parsed, "日付が厳密昇順ではありません")
            prev_date = parsed
            self.assertTrue(name and "," not in name)
            if date_str == "2026-11-23" and name == "勤労感謝の日":
                seen_2026_11_23 = True

        self.assertTrue(seen_2026_11_23, "2026-11-23,勤労感謝の日 が見つかりません")


if __name__ == "__main__":
    unittest.main()
