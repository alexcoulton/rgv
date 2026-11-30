//! Read search by name on a server (`Request::FindReads`): the server reads the file, and only
//! hits and progress come back.

use std::path::Path;
use std::sync::Arc;

use rgv_hts::{ReadSearch, ReadSearchEnd, ReadSearchEvent};
use rgv_remote_protocol::message::{FindReads, Request, SearchItem, WireError};

use crate::{Client, ServedLocation, alignment::companion};

/// Searches the served file at `location` for `search`, reporting hits and progress to
/// `on_event`. `index` and `reference` are served locations on the same server, when known.
/// `keep_going` returning false cancels the search on the server.
///
/// # Errors
/// When the location is not a served one, the server cannot be reached, or the search fails
/// there (for example, the file cannot be read).
pub fn find_reads(
    client: &Arc<Client>,
    location: &str,
    index: Option<&Path>,
    reference: Option<&Path>,
    search: ReadSearch,
    keep_going: &dyn Fn() -> bool,
    on_event: &mut dyn FnMut(ReadSearchEvent),
) -> Result<ReadSearchEnd, WireError> {
    let location = ServedLocation::parse(location).map_err(|error| {
        WireError::new(
            rgv_remote_protocol::message::ErrorKind::BadRequest,
            error.to_string(),
        )
    })?;
    let connection = client.connection(&location.target).map_err(|error| {
        WireError::new(
            rgv_remote_protocol::message::ErrorKind::ConnectionLost,
            error.to_string(),
        )
    })?;
    let request = Request::FindReads(FindReads {
        path: location.path.clone(),
        index_path: companion(index, &location.target),
        reference_path: companion(reference, &location.target),
        search,
    });
    let mut stream = connection.start_stream(&request)?;
    while let Some((item, _)) = stream.next_as::<SearchItem>(keep_going)? {
        match item {
            SearchItem::Hit(hit) => on_event(ReadSearchEvent::Hit(hit)),
            SearchItem::Progress(progress) => on_event(ReadSearchEvent::Progress(progress)),
            SearchItem::Done(end) => return Ok(end),
        }
    }
    Ok(ReadSearchEnd::Cancelled)
}
