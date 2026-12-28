use super::*;

wrap_resource_handler! {
    pub struct ProxyResourceHandler {
        req_id: u64,
        proxy: Arc<PendingProxy>,
        registry: Arc<PreviewRegistry>,
        is_artifact: bool,
    }

    impl ResourceHandler {
        fn open(
            &self,
            _request: Option<&mut Request>,
            handle_request: Option<&mut ::std::os::raw::c_int>,
            callback: Option<&mut Callback>,
        ) -> ::std::os::raw::c_int {
            let mut st = self.proxy.state.lock().unwrap();
            if st.canceled || self.proxy.grant.is_revoked() {
                drop(st);
                self.registry.remove_proxy(self.req_id);
                if let Some(h) = handle_request {
                    *h = 1;
                }
                return 0;
            }
            if st.head_ready {
                let ok = st.head_ok;
                drop(st);
                if !ok {
                    self.registry.remove_proxy(self.req_id);
                }
                if let Some(h) = handle_request {
                    *h = 1;
                }
                return i32::from(ok);
            }
            if let Some(h) = handle_request {
                *h = 0;
            }
            st.open_callback = callback.cloned();
            1
        }

        fn response_headers(
            &self,
            response: Option<&mut Response>,
            response_length: Option<&mut i64>,
            _redirect_url: Option<&mut CefString>,
        ) {
            let Some(resp) = response else { return };
            let st = self.proxy.state.lock().unwrap();
            let status_text = match st.status {
                200 => "OK",
                206 => "Partial Content",
                416 => "Range Not Satisfiable",
                _ => "Error",
            };
            resp.set_status(st.status as i32);
            resp.set_status_text(Some(&CefString::from(status_text)));
            resp.set_mime_type(Some(&CefString::from(st.mime.as_str())));
            if let Some(cs) = &st.charset {
                resp.set_charset(Some(&CefString::from(cs.as_str())));
            }
            set_preview_security_headers(
                resp,
                self.is_artifact,
                st.content_length,
                st.content_range.as_deref(),
            );
            if let Some(len) = response_length {
                // On 206 Partial Content, report the total resource size (`total_size` parsed from
                // `Content-Range`) so CEF's `StreamReaderURLLoader` bounds check passes even when
                // `start >= slice_len`.
                *len = if st.status == 416 {
                    0
                } else if st.status == 206 {
                    st.total_size.and_then(|n| i64::try_from(n).ok()).unwrap_or(-1)
                } else {
                    st.content_length.and_then(|n| i64::try_from(n).ok()).unwrap_or(-1)
                };
            }
        }

        fn skip(
            &self,
            bytes_to_skip: i64,
            bytes_skipped: Option<&mut i64>,
            _callback: Option<&mut ResourceSkipCallback>,
        ) -> ::std::os::raw::c_int {
            let mut st = self.proxy.state.lock().unwrap();
            if bytes_to_skip < 0 || st.canceled || self.proxy.grant.is_revoked() || st.status == 416 {
                if let Some(s) = bytes_skipped {
                    *s = -2;
                }
                return 0;
            }
            if bytes_to_skip == 0 {
                if let Some(s) = bytes_skipped {
                    *s = 0;
                }
                return 1;
            }
            let want = bytes_to_skip as u64;
            if st.status == 206 {
                // For `206 Partial Content`, accept ONLY the exact verified `Content-Range` start
                // offset once (the server already sliced at `range_start`); refuse any other skip.
                if !st.skipped_initial && st.range_start == Some(want) {
                    st.skipped_initial = true;
                    if let Some(s) = bytes_skipped {
                        *s = bytes_to_skip;
                    }
                    return 1;
                }
                if let Some(s) = bytes_skipped {
                    *s = -2;
                }
                return 0;
            }
            if st.status == 200 {
                // On a `200 OK` response, actually discard `want` bytes from buffered & incoming
                // chunks so CEF never receives offset-0 bytes when skipping to an offset.
                let max_bytes = self.proxy.grant.kind.max_bytes();
                let next_skip = st.skip_remaining.saturating_add(want);
                if next_skip > max_bytes {
                    if let Some(s) = bytes_skipped {
                        *s = -2;
                    }
                    return 0;
                }
                let mut left = want;
                let mut dropped = 0usize;
                while left > 0 {
                    let Some(mut front) = st.chunks.pop_front() else { break };
                    let drop_n = (front.len() as u64).min(left) as usize;
                    st.queued_bytes = st.queued_bytes.saturating_sub(drop_n);
                    dropped = dropped.saturating_add(drop_n);
                    left -= drop_n as u64;
                    if drop_n < front.len() {
                        st.chunks.push_front(front.split_off(drop_n));
                    }
                }
                st.skip_remaining = st.skip_remaining.saturating_add(left);
                st.unacked_bytes = st.unacked_bytes.saturating_add(dropped);
                let credit = if st.unacked_bytes >= crate::preview::PREVIEW_CREDIT_BATCH_BYTES {
                    std::mem::take(&mut st.unacked_bytes)
                } else {
                    0
                };
                drop(st);
                if credit > 0 {
                    self.proxy.send_credit(credit);
                }
                if let Some(s) = bytes_skipped {
                    *s = bytes_to_skip;
                }
                return 1;
            }
            if let Some(s) = bytes_skipped {
                *s = -2;
            }
            0
        }

        fn read(
            &self,
            data_out: *mut u8,
            bytes_to_read: ::std::os::raw::c_int,
            bytes_read: Option<&mut ::std::os::raw::c_int>,
            callback: Option<&mut ResourceReadCallback>,
        ) -> ::std::os::raw::c_int {
            let Some(out_n) = bytes_read else { return 0 };
            if self.proxy.head_only {
                *out_n = 0;
                return 0;
            }
            if data_out.is_null() || bytes_to_read <= 0 {
                *out_n = 0;
                return 0;
            }
            let mut st = self.proxy.state.lock().unwrap();
            if st.canceled || self.proxy.grant.is_revoked() {
                *out_n = -2;
                return 0;
            }
            if st.status == 416 {
                *out_n = 0;
                return 0;
            }
            if let Some(mut chunk) = st.chunks.pop_front() {
                let max_len = bytes_to_read as usize;
                let n = chunk.len().min(max_len);
                // SAFETY: CEF passes a writable buffer of at least `bytes_to_read` bytes.
                unsafe {
                    std::ptr::copy_nonoverlapping(chunk.as_ptr(), data_out, n);
                }
                st.queued_bytes = st.queued_bytes.saturating_sub(n);
                st.unacked_bytes = st.unacked_bytes.saturating_add(n);
                if n < chunk.len() {
                    st.chunks.push_front(chunk.split_off(n));
                }
                let credit = if st.unacked_bytes >= crate::preview::PREVIEW_CREDIT_BATCH_BYTES {
                    std::mem::take(&mut st.unacked_bytes)
                } else {
                    0
                };
                drop(st);
                if credit > 0 {
                    self.proxy.send_credit(credit);
                }
                *out_n = n as i32;
                return 1;
            }
            if st.remaining_to_deliver == Some(0) && st.skip_remaining == 0 {
                let notify_cancel = !st.cancel_notified;
                st.cancel_notified = true;
                drop(st);
                if notify_cancel {
                    self.proxy.send_cancel();
                }
                self.registry.remove_proxy(self.req_id);
                *out_n = 0;
                return 0;
            }
            if st.ended {
                *out_n = if st.end_ok
                    && st.skip_remaining == 0
                    && st.remaining_to_deliver.is_none_or(|r| r == 0)
                {
                    0
                } else {
                    -2
                };
                return 0;
            }
            let Some(cb) = callback.cloned() else {
                *out_n = -2;
                return 0;
            };
            st.waiting_read = Some(WaitingRead {
                data_out: data_out as usize,
                max_len: bytes_to_read as usize,
                callback: cb,
            });
            let credit = std::mem::take(&mut st.unacked_bytes);
            drop(st);
            if credit > 0 {
                self.proxy.send_credit(credit);
            }
            *out_n = 0;
            1
        }

        fn cancel(&self) {
            self.proxy.cancel();
            self.registry.remove_proxy(self.req_id);
        }
    }
}
