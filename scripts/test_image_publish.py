"""Run with python3 -m unittest discover -s scripts -p test_image_publish.py."""

import unittest
from unittest.mock import patch, call

import image_publish as images


class ReleaseImages(unittest.TestCase):
    def test_two_releases_from_one_revision(self):
        self.assertNotEqual(images.commit_tag("abc", "0.0.3"), images.commit_tag("abc", "0.0.4"))

    def test_only_stable_versions(self):
        for tag in ("v1.0.0-rc.1", "main", "1.0.0", "v1.0"):
            with self.subTest(tag=tag), self.assertRaises(SystemExit):
                images.revision_for(tag)

    @patch.object(images, "promote")
    @patch.object(images, "prepare", side_effect=["one", "two"])
    @patch.object(images, "revision_for", return_value="abc")
    @patch.object(images, "api", return_value={"tag_name": "v0.0.4"})
    def test_backfill_preserves_latest(self, api, resolve, prepare, promote):
        images.publish("hub", "v0.0.3", "abc")
        self.assertEqual(promote.call_args_list, [
            call("hub/" + name, digest, tag)
            for name, digest in (("neoc", "one"), ("neocloud", "two"))
            for tag in ("neoc2-abc-0.0.3", "0.0.3", "v0.0.3")
        ])

    @patch.object(images, "promote")
    @patch.object(images, "prepare", side_effect=["one", "two"])
    @patch.object(images, "revision_for", return_value="abc")
    @patch.object(images, "api", return_value={"tag_name": "v0.0.3"})
    def test_latest_after_version_tags(self, api, resolve, prepare, promote):
        images.publish("hub", "v0.0.3", "abc")
        self.assertEqual(promote.call_args_list[6:], [
            call("hub/neoc", "one", "latest", moving=True),
            call("hub/neocloud", "two", "latest", moving=True),
        ])

    @patch.object(images, "promote")
    @patch.object(images, "prepare", side_effect=["one", SystemExit()])
    @patch.object(images, "revision_for", return_value="abc")
    def test_incomplete_pair(self, resolve, prepare, promote):
        with self.assertRaises(SystemExit):
            images.publish("hub", "v0.0.3", "abc")
        promote.assert_not_called()

    @patch.object(images, "inspect", side_effect=[{"digest": "one"}, None, {"digest": "two"}])
    def test_conflicting_commit(self, inspect):
        with self.assertRaises(SystemExit):
            images.prepare("hub/neoc", "neoc", "abc", "0.0.3")

    @patch.object(images, "verify_index")
    @patch.object(images, "inspect", side_effect=[None, None, {"digest": "one"}])
    def test_retry_uses_existing_digest(self, inspect, verify):
        self.assertEqual(images.prepare("hub/neoc", "neoc", "abc", "0.0.3"), "one")
        verify.assert_called_once_with("hub/neoc", "one", "abc", "0.0.3")
