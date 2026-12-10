#![no_main]

use ko_formats::server_export::{Encoding, check_csv_cells};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    if let Some((&selector, csv)) = bytes.split_first() {
        let encoding = [Encoding::Utf8, Encoding::Cp949, Encoding::Windows1252][usize::from(selector % 3)];
        let _ = check_csv_cells(csv, encoding, |index| (index % 2 == 0) == (selector & 4 == 0));

        // Keep the quoted record structurally valid while mutating its contents.
        let mut quoted = b"Key,Name\n1,\"first\"\"\r\n".to_vec();
        for &byte in csv.iter().take(16_384) {
            if byte == b'"' {
                quoted.push(byte);
            }
            quoted.push(byte);
        }
        quoted.extend_from_slice(b"\nlast\"\n2,next\n");
        let _ = check_csv_cells(&quoted, encoding, |index| index == usize::from(selector & 1));
    }
});
