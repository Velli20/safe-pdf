// Signs documents with a key that only Web Crypto gets to see, and describes signatures.

const encoder = new TextEncoder();

/** The part of `pem` with the label `label`, without its encoding. */
function pemBlock(pem, label) {
  const match = pem.match(new RegExp(`-----BEGIN ${label}-----([^-]+)-----END ${label}-----`));
  if (!match) throw new Error(`The file has no ${label.toLowerCase()} in PEM format.`);
  return Uint8Array.from(atob(match[1].replace(/\s/g, '')), character => character.charCodeAt(0));
}

/** The current time as `prepare_signature` takes it. */
function signingTime(now = new Date()) {
  return {
    year: now.getFullYear(), month: now.getMonth() + 1, day: now.getDate(),
    hour: now.getHours(), minute: now.getMinutes(), second: now.getSeconds(),
    utc_offset_minutes: -now.getTimezoneOffset(),
  };
}

/** Signs `pdf` with a PEM file of the signer's certificate, those of its issuers, and the
 * PKCS #8 key. Returns the saved document. */
export async function signDocument(pdf, pem, fieldName) {
  const key = pemBlock(pem, 'PRIVATE KEY');
  const certificates = pem.match(/-----BEGIN CERTIFICATE-----[^-]+-----END CERTIFICATE-----/g) ?? [];
  const request = { field_name: fieldName, signed_at: signingTime() };
  const prepared = pdf.prepare_signature(JSON.stringify(request), encoder.encode(certificates.join('\n')));
  let signature;
  try {
    const algorithm = JSON.parse(prepared.algorithm());
    const signingKey = await crypto.subtle.importKey('pkcs8', key, algorithm, false, ['sign']);
    signature = await crypto.subtle.sign(algorithm, signingKey, prepared.bytes_to_sign());
  } catch (error) {
    prepared.free();
    throw error;
  }
  // Releases what was prepared, whether it succeeds or not.
  return prepared.finish(new Uint8Array(signature));
}

/** Describes the signatures of `pdf` as it was opened, or returns nothing when it has none. */
export function describeSignatures(pdf) {
  const validation = JSON.parse(pdf.signatures(undefined, Date.now()));
  const signer = signature => signature.signer?.common_name ?? 'an unknown signer';
  const words = text => text.replaceAll('_', ' ');
  const present = validation.signatures.map(signature => {
    const { field, integrity, trust, change_status: changes } = signature;
    return `${field} by ${signer(signature)}: ${integrity.status}, ${words(trust.status)}, ${words(changes)}`;
  });
  const removed = validation.removed.map(({ removal, signature }) =>
    `REMOVED ${signature.field} by ${signer(signature)} (${words(removal)}), was ${signature.integrity.status}`);
  const notes = validation.is_history_complete ? [] : ['there can be more removed signatures'];
  return [...present, ...removed, ...notes].join('; ');
}

/** Saves `pdf`, keeping the signatures it has. Lists the fields of those that changes break. */
export function saveDocument(pdf) {
  const impacts = JSON.parse(pdf.signature_impacts());
  // Writing a signed document anew would break its signatures.
  const saved = impacts.length ? pdf.save_incremental() : pdf.save();
  const broken = impacts.filter(impact => impact.breaks_signature).map(impact => impact.field);
  return { saved, broken };
}
