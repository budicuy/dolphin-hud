use core::cmp::Ordering;
use core::ffi::CStr;
use core::fmt;
use core::hash::{Hash, Hasher};
use core::mem::MaybeUninit;
use core::ops::{Deref, DerefMut};

/// Fixed-capacity UTF-8 string stored inline on the stack with a guaranteed NUL terminator.
///
/// Maximum usable byte length is `N.saturating_sub(1)` so `as_c_str()` is always NUL-terminated.
#[derive(Clone, Copy)]
pub struct StackString<const N: usize> {
    buf: [u8; N],
    len: usize,
}

impl<const N: usize> StackString<N> {
    #[inline]
    pub const fn new() -> Self {
        Self {
            buf: [0u8; N],
            len: 0,
        }
    }

    #[inline]
    pub fn from_str_trunc(s: &str) -> Self {
        let mut out = Self::new();
        out.push_str(s);
        out
    }

    /// Creates a `StackString` from raw bytes up to the first NUL byte, replacing invalid UTF-8
    /// sequences cleanly with `'?'` and truncating on a char boundary.
    pub fn from_c_bytes_lossy(bytes: &[u8]) -> Self {
        let mut out = Self::new();
        let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
        let mut slice = &bytes[..end];
        while !slice.is_empty() {
            match core::str::from_utf8(slice) {
                Ok(valid) => {
                    let _ = out.push_str(valid);
                    break;
                }
                Err(err) => {
                    let valid_len = err.valid_up_to();
                    if valid_len > 0
                        && let Ok(valid) = core::str::from_utf8(&slice[..valid_len])
                        && !out.push_str(valid)
                    {
                        break;
                    }
                    if !out.push('?') {
                        break;
                    }
                    let skip = err.error_len().unwrap_or(slice.len() - valid_len);
                    slice = &slice[valid_len + skip..];
                }
            }
        }
        out
    }

    #[inline]
    pub const fn len(&self) -> usize {
        self.len
    }

    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[inline]
    pub const fn capacity(&self) -> usize {
        N.saturating_sub(1)
    }

    #[inline]
    pub fn clear(&mut self) {
        self.len = 0;
        if N > 0 {
            self.buf[0] = 0;
        }
    }

    /// Appends `s`, truncating cleanly at a UTF-8 character boundary if it exceeds capacity.
    /// Returns `true` if the entire string fit without truncation.
    pub fn push_str(&mut self, s: &str) -> bool {
        let cap = self.capacity();
        let avail = cap.saturating_sub(self.len);
        if s.len() <= avail {
            self.buf[self.len..self.len + s.len()].copy_from_slice(s.as_bytes());
            self.len += s.len();
            if N > 0 {
                self.buf[self.len] = 0;
            }
            return true;
        }

        let mut take = avail;
        while take > 0 && !s.is_char_boundary(take) {
            take -= 1;
        }
        if take > 0 {
            self.buf[self.len..self.len + take].copy_from_slice(&s.as_bytes()[..take]);
            self.len += take;
        }
        if N > 0 {
            self.buf[self.len] = 0;
        }
        false
    }

    /// Appends a single Unicode scalar value. Returns `false` if it does not fit.
    pub fn push(&mut self, ch: char) -> bool {
        let mut tmp = [0u8; 4];
        let encoded = ch.encode_utf8(&mut tmp);
        if self.len + encoded.len() > self.capacity() {
            return false;
        }
        self.buf[self.len..self.len + encoded.len()].copy_from_slice(encoded.as_bytes());
        self.len += encoded.len();
        if N > 0 {
            self.buf[self.len] = 0;
        }
        true
    }

    /// Removes and returns the last UTF-8 character, if any.
    pub fn pop(&mut self) -> Option<char> {
        let ch = self.as_str().chars().next_back()?;
        self.len -= ch.len_utf8();
        if N > 0 {
            self.buf[self.len] = 0;
        }
        Some(ch)
    }

    /// Truncates the string to at most `new_len` bytes, snapping down to a UTF-8 char boundary.
    pub fn truncate(&mut self, mut new_len: usize) {
        if new_len >= self.len {
            return;
        }
        while new_len > 0 && !self.as_str().is_char_boundary(new_len) {
            new_len -= 1;
        }
        self.len = new_len;
        if N > 0 {
            self.buf[self.len] = 0;
        }
    }

    #[inline]
    pub fn as_str(&self) -> &str {
        // SAFETY: All mutation methods uphold valid UTF-8 in `buf[..len]`.
        unsafe { core::str::from_utf8_unchecked(&self.buf[..self.len]) }
    }

    #[inline]
    pub fn as_bytes(&self) -> &[u8] {
        &self.buf[..self.len]
    }

    #[inline]
    pub fn as_bytes_with_nul(&self) -> &[u8] {
        if N == 0 {
            b"\0"
        } else {
            &self.buf[..=self.len]
        }
    }

    /// Returns a NUL-terminated C string pointer (`*const u8`).
    #[inline]
    pub fn as_c_str(&self) -> *const u8 {
        if N == 0 {
            c"".as_ptr().cast::<u8>()
        } else {
            self.buf.as_ptr()
        }
    }

    /// Returns a safe `&CStr` view (up to the first NUL byte, guaranteed NUL-terminated).
    #[inline]
    pub fn as_cstr(&self) -> &CStr {
        CStr::from_bytes_until_nul(self.as_bytes_with_nul()).unwrap_or(c"")
    }
}

impl<const N: usize> Default for StackString<N> {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> Deref for StackString<N> {
    type Target = str;

    #[inline]
    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl<const N: usize> AsRef<str> for StackString<N> {
    #[inline]
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl<const N: usize> AsRef<[u8]> for StackString<N> {
    #[inline]
    fn as_ref(&self) -> &[u8] {
        self.as_bytes()
    }
}

impl<const N: usize> PartialEq for StackString<N> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.as_bytes() == other.as_bytes()
    }
}

impl<const N: usize> Eq for StackString<N> {}

impl<const N: usize> PartialEq<str> for StackString<N> {
    #[inline]
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}

impl<const N: usize> PartialEq<&str> for StackString<N> {
    #[inline]
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

impl<const N: usize> PartialOrd for StackString<N> {
    #[inline]
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl<const N: usize> Ord for StackString<N> {
    #[inline]
    fn cmp(&self, other: &Self) -> Ordering {
        self.as_str().cmp(other.as_str())
    }
}

impl<const N: usize> Hash for StackString<N> {
    #[inline]
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.as_str().hash(state);
    }
}

impl<const N: usize> fmt::Display for StackString<N> {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl<const N: usize> fmt::Debug for StackString<N> {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_str(), f)
    }
}

impl<const N: usize> fmt::Write for StackString<N> {
    #[inline]
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let _ = self.push_str(s);
        Ok(())
    }

    #[inline]
    fn write_char(&mut self, c: char) -> fmt::Result {
        let _ = self.push(c);
        Ok(())
    }
}

/// Fixed-capacity vector stored inline on the stack with zero heap allocations.
pub struct StackVec<T, const N: usize> {
    buf: [MaybeUninit<T>; N],
    len: usize,
}

impl<T, const N: usize> StackVec<T, N> {
    #[inline]
    pub const fn new() -> Self {
        Self {
            buf: [const { MaybeUninit::uninit() }; N],
            len: 0,
        }
    }

    #[inline]
    pub const fn len(&self) -> usize {
        self.len
    }

    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[inline]
    pub const fn is_full(&self) -> bool {
        self.len == N
    }

    #[inline]
    pub const fn capacity(&self) -> usize {
        N
    }

    /// Pushes `val` onto the back of the vector. Returns `false` (and drops `val`) if full.
    #[inline]
    pub fn push(&mut self, val: T) -> bool {
        if self.len >= N {
            return false;
        }
        self.buf[self.len].write(val);
        self.len += 1;
        true
    }

    /// Removes and returns the last element, or `None` if empty.
    #[inline]
    pub fn pop(&mut self) -> Option<T> {
        if self.len == 0 {
            return None;
        }
        self.len -= 1;
        // SAFETY: `self.len` was initialized prior to decrementing.
        Some(unsafe { self.buf[self.len].assume_init_read() })
    }

    /// Drops all elements and resets length to zero.
    pub fn clear(&mut self) {
        while self.len > 0 {
            self.len -= 1;
            // SAFETY: Elements in `0..old_len` are initialized.
            unsafe {
                self.buf[self.len].assume_init_drop();
            }
        }
    }

    /// Shortens the vector, dropping elements beyond `new_len`.
    pub fn truncate(&mut self, new_len: usize) {
        while self.len > new_len {
            self.len -= 1;
            // SAFETY: Elements in `new_len..old_len` are initialized.
            unsafe {
                self.buf[self.len].assume_init_drop();
            }
        }
    }

    /// Retains only elements for which `f` returns `true`, preserving order.
    pub fn retain<F: FnMut(&mut T) -> bool>(&mut self, mut f: F) {
        let mut write_idx = 0usize;
        let orig_len = self.len;
        // Set len = 0 while compacting so Drop won't double-drop if `f` panics.
        self.len = 0;
        for read_idx in 0..orig_len {
            // SAFETY: `read_idx < orig_len` is initialized.
            let elem = unsafe { self.buf[read_idx].assume_init_mut() };
            if f(elem) {
                if write_idx != read_idx {
                    // SAFETY: Moving initialized value from `read_idx` to `write_idx`.
                    let val = unsafe { self.buf[read_idx].assume_init_read() };
                    self.buf[write_idx].write(val);
                }
                write_idx += 1;
            } else {
                // SAFETY: Dropping unretained initialized value.
                unsafe {
                    self.buf[read_idx].assume_init_drop();
                }
            }
        }
        self.len = write_idx;
    }

    #[inline]
    pub fn as_slice(&self) -> &[T] {
        // SAFETY: `buf[..self.len]` is initialized.
        unsafe { core::slice::from_raw_parts(self.buf.as_ptr().cast::<T>(), self.len) }
    }

    #[inline]
    pub fn as_mut_slice(&mut self) -> &mut [T] {
        // SAFETY: `buf[..self.len]` is initialized.
        unsafe { core::slice::from_raw_parts_mut(self.buf.as_mut_ptr().cast::<T>(), self.len) }
    }
}

impl<T, const N: usize> Drop for StackVec<T, N> {
    fn drop(&mut self) {
        self.clear();
    }
}

impl<T, const N: usize> Default for StackVec<T, N> {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Clone, const N: usize> Clone for StackVec<T, N> {
    fn clone(&self) -> Self {
        let mut out = Self::new();
        for item in self.as_slice() {
            let _ = out.push(item.clone());
        }
        out
    }
}

impl<T, const N: usize> Deref for StackVec<T, N> {
    type Target = [T];

    #[inline]
    fn deref(&self) -> &[T] {
        self.as_slice()
    }
}

impl<T, const N: usize> DerefMut for StackVec<T, N> {
    #[inline]
    fn deref_mut(&mut self) -> &mut [T] {
        self.as_mut_slice()
    }
}

impl<T: fmt::Debug, const N: usize> fmt::Debug for StackVec<T, N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_slice(), f)
    }
}

impl<T: PartialEq, const N: usize> PartialEq for StackVec<T, N> {
    fn eq(&self, other: &Self) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl<T: Eq, const N: usize> Eq for StackVec<T, N> {}

impl<'a, T, const N: usize> IntoIterator for &'a StackVec<T, N> {
    type Item = &'a T;
    type IntoIter = core::slice::Iter<'a, T>;

    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        self.as_slice().iter()
    }
}

impl<'a, T, const N: usize> IntoIterator for &'a mut StackVec<T, N> {
    type Item = &'a mut T;
    type IntoIter = core::slice::IterMut<'a, T>;

    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        self.as_mut_slice().iter_mut()
    }
}

/// Fixed-capacity `u64 -> T` associative pool stored inline without heap allocations.
pub struct FixedPool<T, const N: usize> {
    slots: [Option<(u64, T)>; N],
    len: usize,
}

impl<T, const N: usize> FixedPool<T, N> {
    #[inline]
    pub const fn new() -> Self {
        Self {
            slots: [const { None }; N],
            len: 0,
        }
    }

    #[inline]
    pub const fn len(&self) -> usize {
        self.len
    }

    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[inline]
    pub const fn capacity(&self) -> usize {
        N
    }

    /// Inserts or replaces the value for `key`. Returns the slot index, or `None` if full.
    pub fn insert(&mut self, key: u64, val: T) -> Option<usize> {
        let mut free_idx = None;
        for (idx, slot) in self.slots.iter_mut().enumerate() {
            match slot {
                Some((k, v)) if *k == key => {
                    *v = val;
                    return Some(idx);
                }
                None if free_idx.is_none() => {
                    free_idx = Some(idx);
                }
                _ => {}
            }
        }
        let idx = free_idx?;
        self.slots[idx] = Some((key, val));
        self.len += 1;
        Some(idx)
    }

    pub fn get(&self, key: u64) -> Option<&T> {
        for slot in &self.slots {
            if let Some((k, v)) = slot
                && *k == key
            {
                return Some(v);
            }
        }
        None
    }

    pub fn get_mut(&mut self, key: u64) -> Option<&mut T> {
        for slot in &mut self.slots {
            if let Some((k, v)) = slot
                && *k == key
            {
                return Some(v);
            }
        }
        None
    }

    pub fn get_by_index(&self, idx: usize) -> Option<(u64, &T)> {
        self.slots
            .get(idx)
            .and_then(|s| s.as_ref().map(|(k, v)| (*k, v)))
    }

    pub fn get_mut_by_index(&mut self, idx: usize) -> Option<(u64, &mut T)> {
        self.slots
            .get_mut(idx)
            .and_then(|s| s.as_mut().map(|(k, v)| (*k, v)))
    }

    pub fn remove(&mut self, key: u64) -> Option<T> {
        for slot in &mut self.slots {
            if let Some((k, _)) = slot
                && *k == key
            {
                self.len -= 1;
                return slot.take().map(|(_, v)| v);
            }
        }
        None
    }

    pub fn retain<F: FnMut(u64, &mut T) -> bool>(&mut self, mut f: F) {
        for slot in &mut self.slots {
            let keep = match slot {
                Some((k, v)) => f(*k, v),
                None => true,
            };
            if !keep {
                *slot = None;
                self.len -= 1;
            }
        }
    }

    pub fn clear(&mut self) {
        for slot in &mut self.slots {
            *slot = None;
        }
        self.len = 0;
    }

    pub fn iter(&self) -> impl Iterator<Item = (u64, &T)> {
        self.slots
            .iter()
            .filter_map(|s| s.as_ref().map(|(k, v)| (*k, v)))
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = (u64, &mut T)> {
        self.slots
            .iter_mut()
            .filter_map(|s| s.as_mut().map(|(k, v)| (*k, v)))
    }
}

impl<T, const N: usize> Default for FixedPool<T, N> {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}
