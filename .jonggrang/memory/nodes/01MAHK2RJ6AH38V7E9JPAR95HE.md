---
id: 01MAHK2RJ6AH38V7E9JPAR95HE
kind: convention
title: 'Review ledger API: the *_lane trait methods carry the lane; the plain ones act in the reviewer''s focus'
about:
- crates/jg-proto/src/lib.rs
- crates/jg-core/src/review.rs
- crates/jg-mcp/src/tools_review.rs
links: []
supersedes: []
by:
  agent: a11
  task: review-lanes
  branch: master
created: 2026-12-23T13:57:32Z
---

review_next_lane/review_approve_lane/review_reject_lane/review_lanes have defaults for fakes. review_claims returns only unapproved claims (ReviewClaim.lane). review_lanes(id) returns required lanes plus any lanes already claimed or approved, as LaneState. Approvals are rows in review_lanes with approved_at set; they are cleared on reject, on done and when a new gate pass re-enters approval.
