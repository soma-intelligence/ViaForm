package blob

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"io"

	"github.com/Azure/azure-sdk-for-go/sdk/azcore"
	"github.com/Azure/azure-sdk-for-go/sdk/azcore/to"
	"github.com/Azure/azure-sdk-for-go/sdk/azidentity"
	"github.com/Azure/azure-sdk-for-go/sdk/storage/azblob"
	"github.com/Azure/azure-sdk-for-go/sdk/storage/azblob/blob"
	"github.com/Azure/azure-sdk-for-go/sdk/storage/azblob/bloberror"
)

// Azure stores blobs in one Azure Blob Storage container. It authenticates
// with DefaultAzureCredential, which on the VM resolves to its managed
// identity (role Storage Blob Data Contributor on the container), so no key
// is ever configured. Not exercised by the tests.
type Azure struct {
	client    *azblob.Client
	container string
}

// NewAzure builds a client for accountURL (https://<account>.blob.core.windows.net).
func NewAzure(accountURL, container string) (*Azure, error) {
	if accountURL == "" || container == "" {
		return nil, errors.New("blob azure: account url and container are required")
	}
	cred, err := azidentity.NewDefaultAzureCredential(nil)
	if err != nil {
		return nil, fmt.Errorf("blob azure: credential: %w", err)
	}
	client, err := azblob.NewClient(accountURL, cred, nil)
	if err != nil {
		return nil, fmt.Errorf("blob azure: client: %w", err)
	}
	return &Azure{client: client, container: container}, nil
}

func (a *Azure) Put(ctx context.Context, key string, data []byte) (bool, error) {
	// If-None-Match: * makes the write fail when the blob exists, which is
	// the write-once rule of Store.
	_, err := a.client.UploadBuffer(ctx, a.container, key, data, &azblob.UploadBufferOptions{
		AccessConditions: &blob.AccessConditions{
			ModifiedAccessConditions: &blob.ModifiedAccessConditions{IfNoneMatch: to.Ptr(azcore.ETagAny)},
		},
		HTTPHeaders: &blob.HTTPHeaders{BlobContentType: to.Ptr("application/octet-stream")},
	})
	if err != nil {
		if bloberror.HasCode(err, bloberror.BlobAlreadyExists, bloberror.ConditionNotMet) {
			return false, nil
		}
		return false, fmt.Errorf("blob azure: upload: %w", err)
	}
	return true, nil
}

func (a *Azure) Get(ctx context.Context, key string) ([]byte, error) {
	resp, err := a.client.DownloadStream(ctx, a.container, key, nil)
	if err != nil {
		if bloberror.HasCode(err, bloberror.BlobNotFound) {
			return nil, ErrNotFound
		}
		return nil, fmt.Errorf("blob azure: download: %w", err)
	}
	defer func() { _ = resp.Body.Close() }()
	var buf bytes.Buffer
	if _, err := io.Copy(&buf, resp.Body); err != nil {
		return nil, fmt.Errorf("blob azure: read: %w", err)
	}
	return buf.Bytes(), nil
}

func (a *Azure) Exists(ctx context.Context, key string) (bool, error) {
	_, err := a.client.ServiceClient().NewContainerClient(a.container).NewBlockBlobClient(key).GetProperties(ctx, nil)
	if err != nil {
		if bloberror.HasCode(err, bloberror.BlobNotFound) {
			return false, nil
		}
		return false, fmt.Errorf("blob azure: properties: %w", err)
	}
	return true, nil
}
